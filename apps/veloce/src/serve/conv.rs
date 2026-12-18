//! Conversations, turns and permissions.

use std::collections::BTreeSet;
use std::sync::Arc;

use serde_json::{Value, json};
use tokio::sync::{broadcast, mpsc, oneshot};
use veloce_core::attachments::is_id;
use veloce_core::hub::Hub;
use veloce_proto::{Activity, ConversationState, Effort};

use super::rpc::{Client, Outcome, Params, Reply, event, notification, relay, reply, unknown};
use super::{Notice, bots};

/// Files of one message.
const MAX_ATTACHMENTS: usize = 20;

/// Implemented methods of this module, announced by `server.hello`.
pub const METHODS: &[&str] = &[
    "conversation.list",
    "conversation.create",
    "conversation.open",
    "conversation.rename",
    "conversation.set_folder",
    "conversation.set_reasoning",
    "conversation.set_plan",
    "plan.approve",
    "plan.finish",
    "conversation.set_model",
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
        "conversation.create" => {
            // Checked before anything is created.
            let model = chosen_model(&hub, &p).await?;
            let created = hub.create(p.text("bot")?, p.optional_text("folder")?)?;
            match model {
                Some(model) => reply(hub.set_model(created.id, Some(model)).await?),
                None => reply(created),
            }
        }
        "conversation.set_model" => {
            let id = p.conversation()?;
            let model = chosen_model(&hub, &p).await?;
            reply(hub.set_model(id, model).await?)
        }
        "conversation.open" => {
            let id = p.conversation()?;
            let opened = hub.open(id)?;
            // Gone before the answer: the interface drops what it sent before it.
            if let Some(old) = client.open.remove(&id) {
                old.abort();
                let _ = old.await;
            }
            let (answered, after) = oneshot::channel();
            client.answered = Some(answered);
            let relay = tokio::spawn(relay(id, opened.events, after, client.out.clone()));
            client.open.insert(id, relay);
            Ok(Reply {
                result: json!({"conversation": opened.conversation, "summary": opened.summary,
                               "history": opened.history, "traces": opened.traces, "notes": opened.notes,
                               "running": opened.started.iter().map(|(call_id, started_ms)| json!({"call_id": call_id, "started_ms": started_ms})).collect::<Vec<_>>()}),
                after: opened.replay.into_iter().map(|e| event(id, e)).collect(),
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
        "conversation.set_plan" => reply(hub.set_plan(p.conversation()?, p.flag("plan")?)?),
        "plan.approve" => {
            let version = u32::try_from(p.number("version")?)
                .map_err(|_| anyhow::anyhow!("`version` is invalid"))?;
            reply(hub.approve_plan(p.conversation()?, version).await?)
        }
        "plan.finish" => reply(hub.finish_plan(p.conversation()?)?),
        "conversation.delete" => {
            let id = p.conversation()?;
            hub.delete_conversation(id).await?;
            let notice = Notice::ConversationsDeleted(vec![id]);
            // Nobody may be listening.
            let _ = client.server.notices.send(notice);
            reply(Value::Null)
        }
        "message.send" => {
            let reasoning: Option<Effort> = p.parsed("reasoning")?;
            let attachments: Vec<String> = p.parsed("attachments")?.unwrap_or_default();
            if attachments.len() > MAX_ATTACHMENTS || !attachments.iter().all(|id| is_id(id)) {
                return Err(anyhow::anyhow!("`attachments` is invalid").into());
            }
            let text = p.text("text")?.to_owned();
            hub.send_with(p.conversation()?, text, reasoning, attachments)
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

/// `provider` and `model` of a request, once the provider is known to offer
/// the model; `None` when both are absent.
async fn chosen_model<'a>(hub: &Hub, p: &Params<'a>) -> anyhow::Result<Option<(&'a str, &'a str)>> {
    let given = |key| Ok::<_, anyhow::Error>(p.optional_text(key)?.filter(|v| !v.is_empty()));
    match (given("provider")?, given("model")?) {
        (None, None) => Ok(None),
        (Some(provider), Some(model)) => {
            let offered = bots::models(&hub.team().config()?, provider).await?;
            anyhow::ensure!(
                offered.iter().any(|m| m == model),
                veloce_i18n::t!(
                    "setup.web.unknown_model",
                    provider = provider,
                    model = model
                )
            );
            Ok(Some((provider, model)))
        }
        _ => anyhow::bail!("`provider` and `model` go together"),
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
    use veloce_core::Team;

    use super::super::Server;
    use super::*;

    #[tokio::test]
    async fn the_model_of_a_conversation_is_checked() {
        let home = std::env::temp_dir().join(format!("veloce-conv-model-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join("bots")).unwrap();
        std::fs::write(
            home.join("config.toml"),
            "[providers.mock]\nkind = \"mock\"\n\
             [providers.locked]\nkind = \"openai\"\nbase_url = \"http://127.0.0.1:9/v1\"\n\
             api_key_env = \"VELOCE_TEST_NO_SUCH_KEY\"\n",
        )
        .unwrap();
        std::fs::write(
            home.join("bots/a.toml"),
            "name='a'\nprovider='mock'\nmodel='m'\n",
        )
        .unwrap();
        let cache = home.join("cache");
        let mut team = Team::new(home, None, None);
        team.attachments = veloce_core::Attachments::new(cache);
        team.open_store().unwrap();
        let server = Server {
            hub: Arc::new(Hub::new(team)),
            token: String::new(),
            public_url: None,
            address: None,
            notices: broadcast::channel(1).0,
            push: super::super::push::Push::idle(),
            updates: super::super::updates::Updates::new(None, broadcast::channel(1).0),
        };
        let mut client = Client::new(Arc::new(server), mpsc::channel(1).0, None);
        let mut ask = async |method: &str, params: Value| {
            call(&mut client, method, Params(&params))
                .await
                .map(|r| r.result)
                .map_err(|e| e.message)
        };

        // A refused model creates nothing.
        let bad = json!({"bot": "a", "provider": "mock", "model": "absent"});
        assert!(ask("conversation.create", bad).await.is_err());
        assert_eq!(ask("conversation.list", json!({})).await, Ok(json!([])));

        let good = json!({"bot": "a", "provider": "mock", "model": "mock"});
        let made = ask("conversation.create", good).await.unwrap();
        assert_eq!(
            (&made["provider"], &made["model"]),
            (&json!("mock"), &json!("mock"))
        );
        let id = made["id"].clone();

        for (provider, model) in [
            (json!("nowhere"), json!("mock")),
            (json!("locked"), json!("mock")),
            (json!("mock"), json!("absent")),
            (json!("mock"), Value::Null),
            (Value::Null, json!("mock")),
        ] {
            let params = json!({"conversation": id, "provider": provider, "model": model});
            assert!(
                ask("conversation.set_model", params.clone()).await.is_err(),
                "{params}"
            );
        }
        let reset = ask("conversation.set_model", json!({"conversation": id}))
            .await
            .unwrap();
        assert_eq!(reset.get("provider"), None);
        assert_eq!(reset.get("model"), None);
        let set = json!({"conversation": id, "provider": "mock", "model": "mock"});
        let set = ask("conversation.set_model", set).await.unwrap();
        assert_eq!(set["model"], "mock");
    }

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
