//! Scripted bots whose replies the tests hold back, shared by the tests of
//! what runs at the same time. The clock is paused: a sleep only ends once
//! nothing else can happen.

#![allow(dead_code)]

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::{StreamExt, stream};
use serde_json::{Value, json};
use tokio::sync::{Barrier, Semaphore};
use veloce_core::{Handle, Session, Store, Team};
use veloce_proto::{Command, ContentPart, Event, Message, ToolCall, Usage};
use veloce_providers::{Chunk, ChunkStream, ClaudeError, Provider, ProviderError, Request};

/// What a bot answers to one request.
pub enum Reply {
    Calls(Vec<(&'static str, Value)>),
    Text(&'static str),
    /// A text cut where the bot wrote a call, which ran nothing.
    Imitated(&'static str),
    /// The same, then real calls.
    ImitatedThen(&'static str, Vec<(&'static str, Value)>),
    /// A text whose second half waits for the test.
    Halves(&'static str, &'static str, Arc<Semaphore>),
    Fail,
    /// The provider refuses the request itself.
    Refused,
    /// The quota of the subscription.
    Limit,
}

/// What a reply waits for.
#[derive(Clone)]
pub enum Gate {
    Open,
    /// For the others of the barrier.
    Met(Arc<Barrier>),
    /// For the test.
    Held(Arc<Semaphore>),
}

#[derive(Default)]
pub struct Plan {
    replies: HashMap<&'static str, VecDeque<(Gate, Reply)>>,
    requests: Vec<Request>,
}

/// One provider for every bot, told apart by their model.
#[derive(Clone, Default)]
pub struct Script(Arc<Mutex<Plan>>);

impl Script {
    pub fn on(&self, bot: &'static str, gate: Gate, reply: Reply) {
        let mut plan = self.0.lock().unwrap();
        plan.replies
            .entry(bot)
            .or_default()
            .push_back((gate, reply));
    }

    pub fn calls(&self, bot: &'static str, calls: Vec<(&'static str, Value)>) {
        self.on(bot, Gate::Open, Reply::Calls(calls));
    }

    pub fn text(&self, bot: &'static str, text: &'static str) {
        self.on(bot, Gate::Open, Reply::Text(text));
    }

    pub fn requests(&self, bot: &str) -> Vec<Request> {
        let plan = self.0.lock().unwrap();
        let mine = plan.requests.iter().filter(|r| r.model == bot);
        mine.cloned().collect()
    }
}

pub fn done() -> Chunk {
    Chunk::Done {
        usage: Usage {
            input_tokens: 100,
            output_tokens: 10,
            cache_read_tokens: 0,
            cache_write_tokens: 0,
        },
        stop_reason: None,
    }
}

impl Provider for Script {
    fn stream(&self, request: Request) -> ChunkStream {
        let mut plan = self.0.lock().unwrap();
        let next = plan
            .replies
            .get_mut(request.model.as_str())
            .and_then(VecDeque::pop_front);
        plan.requests.push(request);
        let number = plan.requests.len();
        let (gate, reply) = next.unwrap_or((Gate::Open, Reply::Text("ok")));
        if let Reply::Halves(first, rest, held) = reply {
            let text = |t: &str| Ok(Chunk::Text(t.into()));
            let rest = async move {
                held.acquire().await.unwrap().forget();
                stream::iter([text(rest), Ok(done())])
            };
            return Box::pin(stream::iter([text(first)]).chain(stream::once(rest).flatten()));
        }
        let chunks = async move {
            match gate {
                Gate::Open => {}
                Gate::Met(barrier) => {
                    barrier.wait().await;
                }
                Gate::Held(held) => held.acquire().await.unwrap().forget(),
            }
            let (before, reply) = match reply {
                Reply::ImitatedThen(text, calls) => (Some(text), Reply::Calls(calls)),
                reply => (None, reply),
            };
            let mut chunks: Vec<Result<Chunk, ProviderError>> = match reply {
                Reply::Calls(calls) => calls
                    .into_iter()
                    .enumerate()
                    .map(|(i, (name, arguments))| {
                        Ok(Chunk::ToolCall(ToolCall {
                            id: format!("c{number}-{i}"),
                            name: name.into(),
                            arguments,
                        }))
                    })
                    .collect(),
                Reply::Text(text) => vec![Ok(Chunk::Text(text.into()))],
                Reply::Imitated(text) => vec![Ok(Chunk::Text(text.into())), Ok(Chunk::Imitated)],
                Reply::ImitatedThen(..) | Reply::Halves(..) => unreachable!("streamed above"),
                Reply::Fail => return vec![Err(ProviderError::Stream("broken".into()))],
                Reply::Refused => {
                    return vec![Err(ProviderError::Status {
                        status: 400,
                        body: "bad image".into(),
                    })];
                }
                Reply::Limit => {
                    return vec![Err(ProviderError::Claude(ClaudeError::Limit(
                        "quota".into(),
                    )))];
                }
            };
            if let Some(text) = before {
                chunks.insert(0, Ok(Chunk::Text(text.into())));
                chunks.push(Ok(Chunk::Imitated));
            }
            chunks.push(Ok(done()));
            chunks
        };
        Box::pin(stream::once(chunks).flat_map(stream::iter))
    }
}

pub struct Fixture {
    pub team: Team,
    pub script: Script,
    pub store: Arc<Store>,
    pub folder: PathBuf,
}

/// `lead`, and `x` and `y` it can call on, all under `policy`.
pub fn fixture(test: &str, policy: &str) -> Fixture {
    let root = std::env::temp_dir().join(format!("veloce-parallel-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let home = root.join("home");
    std::fs::create_dir_all(home.join("bots")).unwrap();
    std::fs::create_dir_all(root.join("ws")).unwrap();
    let price = |bot: &str| {
        format!("[prices.\"s/{bot}\"]\ninput=1.0\noutput=1.0\ncache_read=1.0\ncache_write=1.0\n")
    };
    let config = format!(
        "[providers.s]\nkind='mock'\n{}{}{}{}",
        price("checker"),
        price("lead"),
        price("x"),
        price("y")
    );
    std::fs::write(home.join("config.toml"), config).unwrap();
    for name in ["lead", "x", "y"] {
        let spec = format!(
            "name='{name}'\nprovider='s'\nmodel='{name}'\npolicy='{policy}'\n\
             tools=['ask','read','write','edit']\n"
        );
        std::fs::write(home.join(format!("bots/{name}.toml")), spec).unwrap();
    }
    let script = Script::default();
    let shared = script.clone();
    let folder = root.join("ws").canonicalize().unwrap();
    let mut team = Team::new(home, None, Some(folder.clone()));
    team.attachments = veloce_core::Attachments::new(root.join("cache"));
    team.providers = Arc::new(move |_, _| Ok(Arc::new(shared.clone())));
    let store = team.open_store().unwrap();
    Fixture {
        team,
        script,
        store,
        folder,
    }
}

impl Fixture {
    pub fn session(&self) -> Handle {
        Session::from_team(self.team.clone(), "lead")
            .unwrap()
            .spawn()
    }
}

pub fn ask(bot: &str, question: &str) -> (&'static str, Value) {
    ("ask", json!({"bot": bot, "question": question}))
}

pub fn write(path: &str, content: &str) -> (&'static str, Value) {
    ("write", json!({"path": path, "content": content}))
}

pub fn read(path: &str) -> (&'static str, Value) {
    ("read", json!({"path": path}))
}

pub fn message(text: &str) -> Command {
    Command::SendMessage {
        attachments: Vec::new(),
        text: text.into(),
        reasoning: None,
    }
}

pub async fn send(handle: &mut Handle, command: Command) {
    handle.commands.send(command).await.unwrap();
}

/// The events up to the first that `found` accepts, it included. Fails instead
/// of hanging if it never comes.
pub async fn until(handle: &mut Handle, found: impl Fn(&Event) -> bool) -> Vec<Event> {
    let mut events = Vec::new();
    loop {
        let next = tokio::time::timeout(Duration::from_secs(60), handle.events.recv());
        let Ok(Some(event)) = next.await else {
            panic!("stuck after {events:#?}");
        };
        let stop = found(&event);
        events.push(event);
        if stop {
            return events;
        }
    }
}

pub async fn finish(handle: &mut Handle) -> Vec<Event> {
    until(handle, Event::ends_turn).await
}

/// Everything that happens before the bots can do nothing more.
pub async fn settled(handle: &mut Handle) -> Vec<Event> {
    tokio::time::sleep(Duration::from_secs(1)).await;
    std::iter::from_fn(|| handle.events.try_recv().ok()).collect()
}

/// The result of a call of the first bot.
pub fn result_of<'a>(question: &'a str, events: &'a [Event]) -> impl Fn(&Event) -> bool + 'a {
    let call = events.iter().find_map(|e| match e {
        Event::ToolCallRequested { call, .. } if call.arguments.to_string().contains(question) => {
            Some(call.id.clone())
        }
        _ => None,
    });
    move |e| matches!(e, Event::ToolResult { call_id, .. } if Some(call_id) == call.as_ref())
}

/// `(bots, call id)` of a permission request, however deep.
pub fn asked(event: &Event) -> Option<(Vec<String>, String)> {
    match event {
        Event::PermissionAsked { call_id, .. } => Some((Vec::new(), call_id.clone())),
        Event::Delegated { bot, event, .. } => {
            let (mut bots, id) = asked(event)?;
            bots.insert(0, bot.clone());
            Some((bots, id))
        }
        _ => None,
    }
}

pub fn answer(call_id: &str, allow: bool) -> Command {
    Command::Permission {
        call_id: call_id.into(),
        allow,
    }
}

/// `(content, is error)` of the results in a request, in order.
pub fn results(messages: &[Message]) -> Vec<(String, bool)> {
    let parts = messages.iter().flat_map(|m| &m.content);
    parts
        .filter_map(|p| match p {
            ContentPart::ToolResult {
                content, is_error, ..
            } => Some((content.clone(), *is_error)),
            _ => None,
        })
        .collect()
}

pub fn ok(content: &str) -> (String, bool) {
    (content.into(), false)
}
