//! Conversations, turns and permissions.

use serde_json::{Value, json};
use veloce_proto::Effort;

use super::rpc::{Client, Outcome, Params, Reply, event, relay, reply, unknown};

/// Implemented methods of this module, announced by `server.hello`.
pub const METHODS: &[&str] = &[
    "conversation.list",
    "conversation.create",
    "conversation.open",
    "conversation.set_folder",
    "conversation.delete",
    "message.send",
    "turn.cancel",
    "permission.answer",
];

pub async fn call(client: &mut Client, method: &str, p: Params<'_>) -> Outcome {
    let hub = client.server.hub.clone();
    match method {
        "conversation.list" => reply(hub.conversations()?),
        "conversation.create" => reply(hub.create(p.text("bot")?, p.optional_text("folder")?)?),
        "conversation.open" => {
            let id = p.conversation()?;
            let opened = hub.open(id)?;
            let relay = tokio::spawn(relay(id, opened.events, client.out.clone()));
            if let Some(old) = client.open.insert(id, relay) {
                old.abort();
            }
            Ok(Reply {
                result: json!({"conversation": opened.conversation, "summary": opened.summary,
                               "history": opened.history}),
                after: opened.pending.map(|e| event(id, e)),
            })
        }
        "conversation.set_folder" => reply(
            hub.set_folder(p.conversation()?, p.optional_text("folder")?)
                .await?,
        ),
        "conversation.delete" => {
            hub.delete_conversation(p.conversation()?).await?;
            reply(Value::Null)
        }
        "message.send" => {
            let reasoning: Option<Effort> = p.parsed("reasoning")?;
            hub.send(p.conversation()?, p.text("text")?.to_owned(), reasoning)
                .await?;
            reply(Value::Null)
        }
        "turn.cancel" => {
            hub.cancel(p.conversation()?).await?;
            reply(Value::Null)
        }
        "permission.answer" => {
            let allow = p.flag("allow")?;
            let call = p.text("call_id")?.to_owned();
            reply(hub.answer(p.conversation()?, call, allow).await?)
        }
        _ => unknown(method),
    }
}
