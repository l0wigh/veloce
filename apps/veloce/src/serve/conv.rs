//! Conversations, turns and permissions.

use std::collections::BTreeSet;
use std::sync::Arc;

use serde_json::{Value, json};
use tokio::sync::{broadcast, mpsc, oneshot};
use veloce_core::hub::Hub;
use veloce_proto::{Activity, ConversationState, Effort};

use super::rpc::{Client, Outcome, Params, Reply, event, notification, relay, reply, unknown};

/// Implemented methods of this module, announced by `server.hello`.
pub const METHODS: &[&str] = &[
    "conversation.list",
    "conversation.create",
    "conversation.open",
    "conversation.rename",
    "conversation.set_folder",
    "conversation.set_reasoning",
    "conversation.delete",
    "message.send",
    "turn.cancel",
    "turn.undo",
    "permission.answer",
    "activity.subscribe",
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
                after: opened.pending.into_iter().map(|e| event(id, e)).collect(),
            })
        }
        "conversation.set_folder" => reply(
            hub.set_folder(p.conversation()?, p.optional_text("folder")?)
                .await?,
        ),
        "conversation.rename" => reply(hub.rename(p.conversation()?, p.text("title")?)?),
        "conversation.set_reasoning" => {
            reply(hub.set_reasoning(p.conversation()?, p.parsed("reasoning")?)?)
        }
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
        "turn.undo" => reply(hub.undo(p.conversation()?)?),
        "activity.subscribe" => {
            // Listening before looking: no change falls in between.
            let changes = hub.watch();
            let now = hub.activity();
            if !client.watching {
                client.watching = true;
                let (answered, after) = oneshot::channel();
                client.answered = Some(answered);
                let task = activity(hub, changes, now.clone(), after, client.out.clone());
                client.tasks.push(tokio::spawn(task));
            }
            reply(now)
        }
        "permission.answer" => {
            let allow = p.flag("allow")?;
            let call = p.text("call_id")?.to_owned();
            reply(hub.answer(p.conversation()?, call, allow).await?)
        }
        _ => unknown(method),
    }
}

/// The conversations an interface believes to be working.
fn note(busy: &mut BTreeSet<i64>, change: Activity) {
    if change.state == ConversationState::Idle {
        busy.remove(&change.conversation);
    } else {
        busy.insert(change.conversation);
    }
}

/// What to say after changes were lost: the current states, and `idle` for
/// the conversations closed meanwhile.
fn caught_up(busy: &BTreeSet<i64>, now: Vec<Activity>) -> Vec<Activity> {
    let closed = busy
        .iter()
        .filter(|id| now.iter().all(|a| a.conversation != **id))
        .map(|&conversation| Activity {
            conversation,
            state: ConversationState::Idle,
        });
    closed.collect::<Vec<_>>().into_iter().chain(now).collect()
}

/// `activity` notifications. A slow connection only delays this task: the hub
/// never waits for it.
async fn activity(
    hub: Arc<Hub>,
    mut changes: broadcast::Receiver<Activity>,
    first: Vec<Activity>,
    answered: oneshot::Receiver<()>,
    out: mpsc::Sender<String>,
) {
    let mut busy = BTreeSet::new();
    first.into_iter().for_each(|a| note(&mut busy, a));
    // Nothing is ever sent: the drop of the sender is the signal.
    let _ = answered.await;
    loop {
        let news = match changes.recv().await {
            Ok(change) => vec![change],
            Err(broadcast::error::RecvError::Lagged(_)) => {
                changes = changes.resubscribe();
                caught_up(&busy, hub.activity())
            }
            Err(broadcast::error::RecvError::Closed) => return,
        };
        for change in news {
            note(&mut busy, change);
            if out
                .send(notification("activity", json!(change)))
                .await
                .is_err()
            {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn after_a_loss_closed_conversations_are_reported_idle() {
        let at = |conversation, state| Activity {
            conversation,
            state,
        };
        let mut busy = BTreeSet::new();
        note(&mut busy, at(1, ConversationState::Running));
        note(&mut busy, at(2, ConversationState::Permission));
        note(&mut busy, at(3, ConversationState::Running));
        note(&mut busy, at(3, ConversationState::Idle));
        assert_eq!(
            caught_up(&busy, vec![at(2, ConversationState::Running)]),
            [
                at(1, ConversationState::Idle),
                at(2, ConversationState::Running)
            ]
        );
    }
}
