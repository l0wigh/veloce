//! Conversations, turns and permissions.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use anyhow::Context as _;
use serde_json::{Value, json};
use tokio::sync::{broadcast, mpsc, oneshot};
use veloce_core::attachments::is_id;
use veloce_core::hub::{GoalLimits, Hub};
use veloce_proto::{Activity, ConversationState, Effort, Pulse, TaskState};

use super::rpc::{Client, Outcome, Params, Reply, event, notification, relay, reply, unknown};
use super::{Notice, bots, quotas};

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
    "conversation.set_copilot",
    "plan.approve",
    "plan.finish",
    "goal.start",
    "goal.stop",
    "goal.resume",
    "goal.close",
    "conversation.set_model",
    "conversation.delete",
    "message.send",
    "turn.cancel",
    "turn.undo",
    "task.list",
    "task.stop",
    "task.restart",
    "permission.answer",
    "question.answer",
    "activity.subscribe",
    "overview.subscribe",
    "conversation.read",
];

/// The uploaded files of a message, none if there is no such parameter.
fn attachments(p: &Params<'_>) -> anyhow::Result<Vec<String>> {
    let ids: Vec<String> = p.parsed("attachments")?.unwrap_or_default();
    if ids.len() > MAX_ATTACHMENTS || !ids.iter().all(|id| is_id(id)) {
        anyhow::bail!("`attachments` is invalid");
    }
    Ok(ids)
}

pub async fn call(client: &mut Client, method: &str, p: Params<'_>) -> Outcome {
    let hub = client.server.hub.clone();
    match method {
        "conversation.list" => reply(hub.conversations()?),
        "conversation.create" => {
            // Checked before anything is created.
            let model = chosen_model(&hub, &p).await?;
            let created = hub.create(p.text("bot")?, p.optional_text("folder")?)?;
            match model {
                Some(model) => {
                    let set = hub.set_model(created.id, Some(model)).await?;
                    quotas::tell(&client.server);
                    reply(set)
                }
                None => reply(created),
            }
        }
        "conversation.set_model" => {
            let id = p.conversation()?;
            let model = chosen_model(&hub, &p).await?;
            let set = hub.set_model(id, model).await?;
            // The provider may be in use only from now on.
            quotas::tell(&client.server);
            reply(set)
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
                               "questions": veloce_core::questions::series(&opened.history).into_iter()
                                   .map(|s| json!({"call_id": s.call_id, "questions": s.questions})).collect::<Vec<_>>(),
                               "running": opened.started.iter().map(|(call_id, started_ms)| json!({"call_id": call_id, "started_ms": started_ms})).collect::<Vec<_>>()}),
                after: opened.replay.into_iter().map(|e| event(id, e)).collect(),
            })
        }
        "conversation.set_folder" => reply(
            hub.set_folder(p.conversation()?, p.optional_text("folder")?)
                .await?,
        ),
        "conversation.read" => {
            let read = hub.read(p.conversation()?)?;
            // The other devices take the dot off; this one has the answer.
            reply(read)
        }
        "conversation.rename" => reply(hub.rename(p.conversation()?, p.text("title")?)?),
        "conversation.set_reasoning" => {
            reply(hub.set_reasoning(p.conversation()?, p.parsed("reasoning")?)?)
        }
        "conversation.set_plan" => reply(hub.set_plan(p.conversation()?, p.flag("plan")?)?),
        "conversation.set_copilot" => {
            reply(hub.set_copilot(p.conversation()?, p.flag("copilot")?)?)
        }
        "plan.approve" => {
            let version = u32::try_from(p.number("version")?)
                .map_err(|_| anyhow::anyhow!("`version` is invalid"))?;
            reply(hub.approve_plan(p.conversation()?, version).await?)
        }
        "plan.finish" => reply(hub.finish_plan(p.conversation()?)?),
        "goal.start" => {
            let max_turns = match p.optional_number("max_turns")? {
                Some(n) => {
                    u32::try_from(n).map_err(|_| anyhow::anyhow!("`max_turns` is invalid"))?
                }
                None => veloce_core::goal::DEFAULT_TURNS,
            };
            let cap: Option<f64> = p.parsed("cap_usd")?;
            let minutes = match p.optional_number("max_minutes")? {
                Some(n) => Some(
                    u32::try_from(n).map_err(|_| anyhow::anyhow!("`max_minutes` is invalid"))?,
                ),
                None => None,
            };
            let plan_version = match p.optional_number("plan_version")? {
                Some(n) => Some(
                    u32::try_from(n).map_err(|_| anyhow::anyhow!("`plan_version` is invalid"))?,
                ),
                None => None,
            };
            reply(
                hub.start_goal_with(
                    p.conversation()?,
                    p.text("objective")?.to_owned(),
                    attachments(&p)?,
                    GoalLimits {
                        max_turns,
                        cap_usd: cap,
                        max_minutes: minutes,
                    },
                    plan_version,
                )
                .await?,
            )
        }
        "goal.stop" => reply(hub.stop_goal(p.conversation()?).await?),
        "goal.resume" => reply(hub.resume_goal(p.conversation()?).await?),
        "goal.close" => reply(hub.close_goal(p.conversation()?)?),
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
            let attachments = attachments(&p)?;
            let text = p.text("text")?.to_owned();
            let id = p.conversation()?;
            if p.optional_flag("spoken")? {
                hub.say(id, text, reasoning, attachments).await?;
            } else {
                hub.send_with(id, text, reasoning, attachments).await?;
            }
            reply(Value::Null)
        }
        "question.answer" => {
            let replies: Vec<veloce_proto::Reply> = p
                .parsed("replies")?
                .ok_or_else(|| anyhow::anyhow!("`replies` is required"))?;
            let reasoning: Option<Effort> = p.parsed("reasoning")?;
            let call = p.text("id")?.to_owned();
            hub.answer_questions(p.conversation()?, call, replies, reasoning)
                .await?;
            reply(Value::Null)
        }
        "turn.cancel" => {
            hub.cancel(p.conversation()?).await?;
            reply(Value::Null)
        }
        "turn.undo" => reply(hub.undo(p.conversation()?)?),
        "task.list" => {
            let id = p.conversation()?;
            let state: Option<TaskState> = p.parsed("state")?;
            let mut tasks = hub.tasks()?.list(id).map_err(anyhow::Error::msg)?;
            if let Some(state) = state {
                tasks.retain(|t| t.state == state);
            }
            reply(tasks)
        }
        "task.stop" => {
            let id = p.conversation()?;
            let ticket = p.number("id")?;
            reply(hub.stop_task(id, ticket)?)
        }
        "task.restart" => {
            let id = p.conversation()?;
            let ticket = p.number("id")?;
            reply(hub.restart_task(id, ticket).await?)
        }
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
        "overview.subscribe" => {
            // As above: listening before looking.
            let changes = hub.watch_pulses();
            let now = hub.pulses();
            if !client.overviewing {
                client.overviewing = true;
                let (answered, after) = oneshot::channel();
                client.answered = Some(answered);
                let task = overview(hub, changes, now.clone(), after, client.out.clone());
                client.tasks.push(tokio::spawn(task));
            }
            reply(now)
        }
        "permission.answer" => {
            let allow = p.flag("allow")?;
            let call = p.text("call_id")?.to_owned();
            let id = p.conversation()?;
            // "Always allow": the rule is written before the answer, from the
            // name the server announced for this request. If it cannot be
            // written, the request stays pending.
            if allow && p.optional_flag("always")? {
                let tool = hub
                    .pending_tool(id, &call)
                    .context("no such request is waiting")?;
                crate::setup::allow_tool(&hub.team().global, &tool)?;
            }
            reply(hub.answer(id, call, allow).await?)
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
            awaiting_answer: false,
            goal: None,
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

/// Tells every connection when a conversation turns unread or is read.
pub fn watch(hub: &Arc<Hub>, notices: broadcast::Sender<Notice>) {
    let hub = hub.clone();
    let mut changes = hub.watch_conversations();
    tokio::spawn(async move {
        loop {
            let id = match changes.recv().await {
                Ok(id) => id,
                // Changes were lost: they cannot be found again.
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => return,
            };
            // Deleted meanwhile: nothing to tell.
            if let Ok(conversation) = hub.conversation(id) {
                // Nobody listening is not an error.
                let _ = notices.send(Notice::Conversation(Box::new(conversation)));
            }
        }
    });
}

/// What to say after pulses were lost: the current ones, and an idle pulse
/// for the conversations closed meanwhile.
fn caught_up_pulses(known: &HashMap<i64, Pulse>, now: Vec<Pulse>) -> Vec<Pulse> {
    let mut closed: Vec<Pulse> = known
        .values()
        .filter(|p| now.iter().all(|n| n.conversation != p.conversation))
        .map(|p| Pulse {
            state: ConversationState::Idle,
            awaiting_answer: false,
            turn_started_at: None,
            calls: Vec::new(),
            permission: None,
            ..p.clone()
        })
        .collect();
    closed.sort_by_key(|p| p.conversation);
    closed.into_iter().chain(now).collect()
}

/// `pulse` notifications, as `activity` does for the states.
async fn overview(
    hub: Arc<Hub>,
    mut changes: broadcast::Receiver<Pulse>,
    first: Vec<Pulse>,
    answered: oneshot::Receiver<()>,
    out: mpsc::Sender<String>,
) {
    let mut known: HashMap<i64, Pulse> = first.into_iter().map(|p| (p.conversation, p)).collect();
    let _ = answered.await;
    loop {
        let news = match changes.recv().await {
            Ok(change) => vec![change],
            Err(broadcast::error::RecvError::Lagged(_)) => {
                changes = changes.resubscribe();
                caught_up_pulses(&known, hub.pulses())
            }
            Err(broadcast::error::RecvError::Closed) => return,
        };
        for change in news {
            known.insert(change.conversation, change.clone());
            if out
                .send(notification("pulse", json!(change)))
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

    fn pulse(conversation: i64, state: ConversationState) -> Pulse {
        Pulse {
            conversation,
            bot: "a".into(),
            state,
            awaiting_answer: false,
            turn_started_at: None,
            last_tool: None,
            calls: Vec::new(),
            tasks: Vec::new(),
            judged: Vec::new(),
            permission: None,
            questions: 0,
            goal: None,
            plan: None,
        }
    }

    #[tokio::test]
    async fn every_connection_hears_when_a_conversation_turns_unread_or_is_read() {
        let home = std::env::temp_dir().join(format!("veloce-conv-read-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join("bots")).unwrap();
        std::fs::write(
            home.join("config.toml"),
            "[providers.mock]\nkind = \"mock\"\n",
        )
        .unwrap();
        std::fs::write(
            home.join("bots/a.toml"),
            "name='a'\nprovider='mock'\nmodel='m'\n",
        )
        .unwrap();
        let mut team = Team::new(home.clone(), None, None);
        team.attachments = veloce_core::Attachments::new(home.join("cache"));
        team.open_store().unwrap();
        let hub = Arc::new(Hub::new(team));
        let (notices, mut heard) = broadcast::channel(16);
        watch(&hub, notices.clone());
        let server = Server {
            hub: hub.clone(),
            token: String::new(),
            public_url: None,
            address: None,
            notices,
            push: super::super::push::Push::idle(),
            oauth: Default::default(),
            installs: Default::default(),
            signins: Default::default(),
            allowances: Default::default(),
            quotas: Default::default(),
            voice: crate::serve::voice::Voice::new().unwrap(),
            updates: super::super::updates::Updates::new(None, broadcast::channel(1).0),
        };
        let mut client = Client::new(Arc::new(server), mpsc::channel(1).0, None);
        assert!(METHODS.contains(&"conversation.read"));
        let id = hub.create("a", None).unwrap().id;
        let next = async |heard: &mut broadcast::Receiver<Notice>| {
            let notice = tokio::time::timeout(std::time::Duration::from_secs(10), heard.recv())
                .await
                .unwrap()
                .unwrap();
            match notice {
                Notice::Conversation(c) => *c,
                other => panic!("{other:?}"),
            }
        };

        hub.send(id, "hi".into(), None).await.unwrap();
        let told = next(&mut heard).await;
        assert_eq!((told.id, told.unread), (id, true));

        let params = json!({"conversation": id});
        let read = call(&mut client, "conversation.read", Params(&params))
            .await
            .map_err(|e| e.message)
            .unwrap();
        assert_eq!(read.result["id"], id);
        assert!(read.result.get("unread").is_none(), "{}", read.result);
        let told = next(&mut heard).await;
        assert_eq!((told.id, told.unread), (id, false));
        // The notification is what the other devices receive.
        let line = match client.hear(Notice::Conversation(Box::new(told))) {
            super::super::rpc::Heard::Send(line) => line,
            _ => panic!("not sent"),
        };
        assert!(line.contains("conversation_updated"), "{line}");
        let params = json!({"conversation": 4242});
        assert!(
            call(&mut client, "conversation.read", Params(&params))
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn a_slow_overview_is_given_the_current_pulses_again() {
        let home = std::env::temp_dir().join(format!("veloce-conv-pulse-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join("bots")).unwrap();
        std::fs::write(
            home.join("config.toml"),
            "[providers.mock]\nkind = \"mock\"\n",
        )
        .unwrap();
        std::fs::write(
            home.join("bots/a.toml"),
            "name='a'\nprovider='mock'\nmodel='m'\n",
        )
        .unwrap();
        let mut team = Team::new(home.clone(), None, None);
        team.attachments = veloce_core::Attachments::new(home.join("cache"));
        team.open_store().unwrap();
        let hub = Arc::new(Hub::new(team));
        let id = hub.create("a", None).unwrap().id;
        let _open = hub.open(id).unwrap();

        // The listener knew a conversation (7) that is closed now.
        let mut busy = pulse(7, ConversationState::Running);
        busy.calls.push(veloce_proto::PulseCall {
            bot: "x".into(),
            call_id: None,
            ticket: None,
            background: false,
            started_at: 1,
            last_tool: None,
        });
        let (changes, slow) = broadcast::channel(2);
        let (out, mut heard) = mpsc::channel(16);
        let (answered, after) = oneshot::channel();
        drop(answered);
        for n in 0..5 {
            changes
                .send(pulse(100 + n, ConversationState::Idle))
                .unwrap();
        }
        tokio::spawn(overview(hub.clone(), slow, vec![busy], after, out));

        let mut told = Vec::new();
        for _ in 0..2 {
            let line = tokio::time::timeout(std::time::Duration::from_secs(5), heard.recv())
                .await
                .unwrap()
                .unwrap();
            let line: Value = serde_json::from_str(&line).unwrap();
            assert_eq!(line["method"], "pulse");
            told.push(serde_json::from_value::<Pulse>(line["params"].clone()).unwrap());
        }
        // The closed one is idle with nothing under way, the open one is as it is.
        assert_eq!(told[0].conversation, 7);
        assert_eq!(told[0].state, ConversationState::Idle);
        assert!(told[0].calls.is_empty());
        assert_eq!(told[1].conversation, id);
        assert_eq!(told[1].bot, "a");
        // And it goes on afterwards.
        changes.send(pulse(id, ConversationState::Running)).unwrap();
        let line = heard.recv().await.unwrap();
        assert!(line.contains("running"), "{line}");
    }

    #[tokio::test]
    async fn a_goal_is_started_stopped_and_closed_by_the_methods() {
        let home = std::env::temp_dir().join(format!("veloce-conv-goal-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join("bots")).unwrap();
        std::fs::write(
            home.join("config.toml"),
            "[providers.mock]\nkind = \"mock\"\n",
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
            oauth: Default::default(),
            installs: Default::default(),
            signins: Default::default(),
            allowances: Default::default(),
            quotas: Default::default(),
            voice: crate::serve::voice::Voice::new().unwrap(),
            updates: super::super::updates::Updates::new(None, broadcast::channel(1).0),
        };
        let mut client = Client::new(Arc::new(server), mpsc::channel(1).0, None);
        let mut ask = async |method: &str, params: Value| {
            call(&mut client, method, Params(&params))
                .await
                .map(|r| r.result)
                .map_err(|e| e.message)
        };
        for method in ["goal.start", "goal.stop", "goal.resume", "goal.close"] {
            assert!(METHODS.contains(&method), "{method}");
        }
        let id = ask("conversation.create", json!({"bot": "a"}))
            .await
            .unwrap()["id"]
            .clone();
        // Limits are checked before anything starts.
        for bad in [
            json!({"conversation": id, "objective": "  "}),
            json!({"conversation": id, "objective": "go", "max_turns": 0}),
            json!({"conversation": id, "objective": "go", "max_turns": -3}),
            json!({"conversation": id, "objective": "go", "cap_usd": 0}),
            json!({"conversation": id, "objective": "go", "cap_usd": "5"}),
            json!({"conversation": id, "objective": "go", "max_minutes": 2}),
            // From a plan: one that was never proposed, and an invalid version.
            json!({"conversation": id, "objective": "go", "plan_version": 1}),
            json!({"conversation": id, "objective": "go", "plan_version": -1}),
            json!({"conversation": id, "objective": "go", "attachments": ["../x"]}),
            json!({"conversation": id, "objective": "go", "attachments": vec!["a".repeat(64); 21]}),
        ] {
            assert!(ask("goal.start", bad.clone()).await.is_err(), "{bad}");
        }
        assert!(ask("goal.stop", json!({"conversation": id})).await.is_err());
        let started = ask(
            "goal.start",
            json!({"conversation": id, "objective": "Move the tests", "cap_usd": 5, "max_minutes": 60}),
        )
        .await
        .unwrap();
        let goal = &started["goal_state"];
        assert_eq!(goal["objective"], "Move the tests");
        // Twenty turns when none are given.
        assert_eq!(
            (&goal["max_turns"], &goal["cap_microusd"]),
            (&json!(20), &json!(5_000_000))
        );
        assert_eq!(goal["max_minutes"], 60);
        let stopped = ask("goal.stop", json!({"conversation": id})).await.unwrap();
        assert_eq!(stopped["goal_state"]["phase"], "stopped");
        assert_eq!(stopped["goal_state"]["reason"], "stop");
        assert!(
            ask("goal.close", json!({"conversation": id}))
                .await
                .is_err()
        );
    }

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
            oauth: Default::default(),
            installs: Default::default(),
            signins: Default::default(),
            allowances: Default::default(),
            quotas: Default::default(),
            voice: crate::serve::voice::Voice::new().unwrap(),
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
            awaiting_answer: false,
            goal: None,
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

    #[tokio::test]
    async fn questions_are_answered_through_the_rpc() {
        assert!(METHODS.contains(&"question.answer"));
        let home =
            std::env::temp_dir().join(format!("veloce-conv-questions-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join("bots")).unwrap();
        std::fs::write(
            home.join("config.toml"),
            "[providers.mock]\nkind = \"mock\"\n",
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
            oauth: Default::default(),
            installs: Default::default(),
            signins: Default::default(),
            allowances: Default::default(),
            quotas: Default::default(),
            voice: crate::serve::voice::Voice::new().unwrap(),
            updates: super::super::updates::Updates::new(None, broadcast::channel(1).0),
        };
        let mut client = Client::new(Arc::new(server), mpsc::channel(1).0, None);
        let mut ask = async |method: &str, params: Value| {
            call(&mut client, method, Params(&params))
                .await
                .map(|r| r.result)
                .map_err(|e| e.message)
        };
        let id = ask("conversation.create", json!({"bot": "a"}))
            .await
            .unwrap()["id"]
            .as_i64()
            .unwrap();
        // Until the turn is over and the state read again.
        async fn settled(
            ask: &mut impl AsyncFnMut(&str, Value) -> Result<Value, String>,
            id: i64,
            awaiting: bool,
        ) -> Value {
            for _ in 0..500 {
                let list = ask("conversation.list", json!({})).await.unwrap();
                let it = list
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|c| c["id"] == id)
                    .unwrap()
                    .clone();
                let idle = it["state"].is_null() || it["state"] == "idle";
                if idle && it["awaiting_answer"].as_bool().unwrap_or(false) == awaiting {
                    return it;
                }
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
            panic!("the conversation never settled");
        }
        let series = json!({"questions": [
            {"title": "Format?", "kind": "single", "options": ["CSV", "JSON"]},
            {"title": "Rows?", "kind": "number", "min": 1, "max": 9, "optional": true},
        ]});
        let text = format!("!call ask_user {series}");
        ask("message.send", json!({"conversation": id, "text": text}))
            .await
            .unwrap();
        settled(&mut ask, id, true).await;
        let history = ask("conversation.open", json!({"conversation": id}))
            .await
            .unwrap();
        let call_id = history["history"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|m| m["content"].as_array().unwrap())
            .find(|p| p["type"] == "tool_call")
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();

        let good = json!([{"type": "choices", "selected": ["CSV"]}, {"type": "skipped"}]);
        let answer = |call: &str, replies: Value| json!({"conversation": id, "id": call, "replies": replies});
        // Refused, with a clear reason: unknown id, replies that do not fit.
        let e = ask("question.answer", answer("nope", good.clone()))
            .await
            .unwrap_err();
        assert!(e.contains("do not exist"), "{e}");
        let wrong = json!([{"type": "choices", "selected": ["XML"]}, {"type": "skipped"}]);
        let e = ask("question.answer", answer(&call_id, wrong))
            .await
            .unwrap_err();
        assert!(e.contains("XML"), "{e}");
        let e = ask("question.answer", answer(&call_id, json!("not a list")))
            .await
            .unwrap_err();
        assert!(e.contains("replies"), "{e}");
        let e = ask(
            "question.answer",
            json!({"conversation": id, "id": call_id}),
        )
        .await
        .unwrap_err();
        assert!(e.contains("replies"), "{e}");
        settled(&mut ask, id, true).await;

        // Accepted: what `message.send` returns.
        let sent = ask("question.answer", answer(&call_id, good.clone()))
            .await
            .unwrap();
        assert_eq!(sent, Value::Null);
        settled(&mut ask, id, false).await;
        // Answered already: refused, with the reason.
        let e = ask("question.answer", answer(&call_id, good))
            .await
            .unwrap_err();
        assert!(e.contains("already answered"), "{e}");
    }

    #[tokio::test]
    async fn tasks_are_listed_through_the_rpc() {
        assert!(METHODS.contains(&"task.list"));
        let home = std::env::temp_dir().join(format!("veloce-conv-tasks-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join("bots")).unwrap();
        std::fs::write(
            home.join("config.toml"),
            "[providers.mock]\nkind = \"mock\"\n",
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
        let store = team.open_store().unwrap();
        team.tasks = Some(Arc::new(veloce_core::TaskStore::open(store).unwrap()));
        let server = Server {
            hub: Arc::new(Hub::new(team)),
            token: String::new(),
            public_url: None,
            address: None,
            notices: broadcast::channel(1).0,
            push: super::super::push::Push::idle(),
            oauth: Default::default(),
            installs: Default::default(),
            signins: Default::default(),
            allowances: Default::default(),
            quotas: Default::default(),
            voice: crate::serve::voice::Voice::new().unwrap(),
            updates: super::super::updates::Updates::new(None, broadcast::channel(1).0),
        };
        let mut client = Client::new(Arc::new(server), mpsc::channel(1).0, None);
        let hub = client.server.hub.clone();
        let mut ask = async |method: &str, params: Value| {
            call(&mut client, method, Params(&params))
                .await
                .map(|r| r.result)
                .map_err(|e| e.message)
        };
        let id = ask("conversation.create", json!({"bot": "a"}))
            .await
            .unwrap()["id"]
            .as_i64()
            .unwrap();
        let other = ask("conversation.create", json!({"bot": "a"}))
            .await
            .unwrap()["id"]
            .as_i64()
            .unwrap();
        let registry = hub.tasks().unwrap().clone();
        let done = registry.insert(id, "a", "b", "ask", "a question").unwrap();
        registry
            .set_state(
                done.id,
                TaskState::Done,
                Some("an answer".into()),
                Some(false),
            )
            .unwrap();
        let running = registry
            .insert(id, "a", "c", "subagent", "another")
            .unwrap();
        registry
            .insert(other, "a", "b", "ask", "elsewhere")
            .unwrap();

        // The conversation sees its own tickets, the oldest first.
        let listed = ask("task.list", json!({"conversation": id})).await.unwrap();
        let listed = listed.as_array().unwrap();
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0]["id"], json!(done.id));
        assert_eq!(listed[0]["state"], "done");
        assert_eq!(listed[0]["result"], "an answer");
        assert_eq!(listed[0]["is_error"], json!(false));
        assert!(listed[0]["ended"].is_number());
        assert_eq!(listed[1]["id"], json!(running.id));
        assert_eq!(listed[1]["state"], "running");
        // What a ticket has not got is absent, not null.
        assert!(listed[1].get("result").is_none());
        assert!(listed[1].get("ended").is_none());
        assert!(listed[1].get("is_error").is_none());

        // A state filters; an unknown one is refused.
        let filtered = ask("task.list", json!({"conversation": id, "state": "running"}))
            .await
            .unwrap();
        assert_eq!(filtered.as_array().unwrap().len(), 1);
        assert_eq!(filtered[0]["id"], json!(running.id));
        let none = ask("task.list", json!({"conversation": id, "state": "stopped"}))
            .await
            .unwrap();
        assert_eq!(none, json!([]));
        assert!(
            ask("task.list", json!({"conversation": id, "state": "nope"}))
                .await
                .is_err()
        );
        // Another conversation sees only its own.
        let elsewhere = ask("task.list", json!({"conversation": other}))
            .await
            .unwrap();
        assert_eq!(elsewhere.as_array().unwrap().len(), 1);
        assert_eq!(elsewhere[0]["conversation"], json!(other));
        // A conversation is required.
        assert!(ask("task.list", json!({})).await.is_err());
    }

    #[tokio::test]
    async fn tasks_are_stopped_and_restarted_through_the_rpc() {
        assert!(METHODS.contains(&"task.stop"));
        assert!(METHODS.contains(&"task.restart"));
        let home =
            std::env::temp_dir().join(format!("veloce-conv-tasks-stop-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join("bots")).unwrap();
        std::fs::write(
            home.join("config.toml"),
            "[providers.mock]\nkind = \"mock\"\n",
        )
        .unwrap();
        std::fs::write(
            home.join("bots/a.toml"),
            "name='a'\nprovider='mock'\nmodel='m'\ntools=['ask']\n",
        )
        .unwrap();
        std::fs::write(
            home.join("bots/b.toml"),
            "name='b'\nprovider='mock'\nmodel='m'\n",
        )
        .unwrap();
        let cache = home.join("cache");
        let mut team = Team::new(home, None, None);
        team.attachments = veloce_core::Attachments::new(cache);
        let store = team.open_store().unwrap();
        team.tasks = Some(Arc::new(veloce_core::TaskStore::open(store).unwrap()));
        let server = Server {
            hub: Arc::new(Hub::new(team)),
            token: String::new(),
            public_url: None,
            address: None,
            notices: broadcast::channel(1).0,
            push: super::super::push::Push::idle(),
            oauth: Default::default(),
            installs: Default::default(),
            signins: Default::default(),
            allowances: Default::default(),
            quotas: Default::default(),
            voice: crate::serve::voice::Voice::new().unwrap(),
            updates: super::super::updates::Updates::new(None, broadcast::channel(1).0),
        };
        let mut client = Client::new(Arc::new(server), mpsc::channel(1).0, None);
        let hub = client.server.hub.clone();
        let mut ask = async |method: &str, params: Value| {
            call(&mut client, method, Params(&params))
                .await
                .map(|r| r.result)
                .map_err(|e| e.message)
        };
        let id = ask("conversation.create", json!({"bot": "a"}))
            .await
            .unwrap()["id"]
            .as_i64()
            .unwrap();
        let other = ask("conversation.create", json!({"bot": "a"}))
            .await
            .unwrap()["id"]
            .as_i64()
            .unwrap();
        let registry = hub.tasks().unwrap().clone();
        let done = registry.insert(id, "a", "b", "ask", "a question").unwrap();
        registry
            .set_state(
                done.id,
                TaskState::Done,
                Some("an answer".into()),
                Some(false),
            )
            .unwrap();
        let elsewhere = registry
            .insert(other, "a", "b", "ask", "elsewhere")
            .unwrap();

        // Stop: an unknown ticket, another conversation's, one not running.
        let e = ask("task.stop", json!({"conversation": id, "id": 999}))
            .await
            .unwrap_err();
        assert!(e.contains("no ticket"), "{e}");
        let e = ask("task.stop", json!({"conversation": id, "id": elsewhere.id}))
            .await
            .unwrap_err();
        assert!(e.contains("another conversation"), "{e}");
        let e = ask("task.stop", json!({"conversation": id, "id": done.id}))
            .await
            .unwrap_err();
        assert!(e.contains("not running"), "{e}");

        // Restart: an unknown ticket, another conversation's.
        let e = ask("task.restart", json!({"conversation": id, "id": 999}))
            .await
            .unwrap_err();
        assert!(e.contains("no ticket"), "{e}");
        let e = ask(
            "task.restart",
            json!({"conversation": id, "id": elsewhere.id}),
        )
        .await
        .unwrap_err();
        assert!(e.contains("another conversation"), "{e}");

        // Restart replays the kept input server side, as a new ticket.
        let restarted = ask("task.restart", json!({"conversation": id, "id": done.id}))
            .await
            .unwrap();
        let new = restarted["id"].as_i64().unwrap();
        assert_ne!(new, done.id);
        assert_eq!(restarted["state"], json!("running"));
        // The replay runs: b is asked the kept input, and answers.
        let mut seen = Value::Null;
        for _ in 0..500 {
            let listed = ask("task.list", json!({"conversation": id})).await.unwrap();
            let found = listed
                .as_array()
                .unwrap()
                .iter()
                .find(|t| t["id"] == json!(new))
                .cloned();
            match found {
                Some(t) if t["state"] != json!("running") => {
                    seen = t;
                    break;
                }
                _ => tokio::time::sleep(std::time::Duration::from_millis(20)).await,
            }
        }
        assert_eq!(seen["state"], json!("done"), "{seen}");
        assert_eq!(seen["result"], json!("(mock) a question"));
    }
}
