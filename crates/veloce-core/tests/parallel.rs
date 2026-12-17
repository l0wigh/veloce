//! The tool calls of one step that run at the same time.
//!
//! Nothing here depends on real durations: replies are held by barriers and
//! semaphores, and the clock is paused, so that a sleep only ends once nothing
//! else can happen.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::{StreamExt, stream};
use serde_json::{Value, json};
use tokio::sync::{Barrier, Semaphore};
use veloce_core::hub::Hub;
use veloce_core::{Handle, Session, Store, Team};
use veloce_proto::{Command, ContentPart, Event, Message, Role, ToolCall, Usage};
use veloce_providers::{Chunk, ChunkStream, Provider, ProviderError, Request};

/// What a bot answers to one request.
enum Reply {
    Calls(Vec<(&'static str, Value)>),
    Text(&'static str),
    Fail,
}

/// What a reply waits for.
#[derive(Clone)]
enum Gate {
    Open,
    /// For the others of the barrier.
    Met(Arc<Barrier>),
    /// For the test.
    Held(Arc<Semaphore>),
}

#[derive(Default)]
struct Plan {
    replies: HashMap<&'static str, VecDeque<(Gate, Reply)>>,
    requests: Vec<Request>,
}

/// One provider for every bot, told apart by their model.
#[derive(Clone, Default)]
struct Script(Arc<Mutex<Plan>>);

impl Script {
    fn on(&self, bot: &'static str, gate: Gate, reply: Reply) {
        let mut plan = self.0.lock().unwrap();
        plan.replies
            .entry(bot)
            .or_default()
            .push_back((gate, reply));
    }

    fn calls(&self, bot: &'static str, calls: Vec<(&'static str, Value)>) {
        self.on(bot, Gate::Open, Reply::Calls(calls));
    }

    fn text(&self, bot: &'static str, text: &'static str) {
        self.on(bot, Gate::Open, Reply::Text(text));
    }

    fn requests(&self, bot: &str) -> Vec<Request> {
        let plan = self.0.lock().unwrap();
        let mine = plan.requests.iter().filter(|r| r.model == bot);
        mine.cloned().collect()
    }
}

fn done() -> Chunk {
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
        let chunks = async move {
            match gate {
                Gate::Open => {}
                Gate::Met(barrier) => {
                    barrier.wait().await;
                }
                Gate::Held(held) => held.acquire().await.unwrap().forget(),
            }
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
                Reply::Fail => return vec![Err(ProviderError::Stream("broken".into()))],
            };
            chunks.push(Ok(done()));
            chunks
        };
        Box::pin(stream::once(chunks).flat_map(stream::iter))
    }
}

struct Fixture {
    team: Team,
    script: Script,
    store: Arc<Store>,
    folder: PathBuf,
}

/// `lead`, and `x` and `y` it can call on, all under `policy`.
fn fixture(test: &str, policy: &str) -> Fixture {
    let root = std::env::temp_dir().join(format!("veloce-parallel-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let home = root.join("home");
    std::fs::create_dir_all(home.join("bots")).unwrap();
    std::fs::create_dir_all(root.join("ws")).unwrap();
    let price = |bot: &str| {
        format!("[prices.\"s/{bot}\"]\ninput=1.0\noutput=1.0\ncache_read=1.0\ncache_write=1.0\n")
    };
    let config = format!(
        "[providers.s]\nkind='mock'\n{}{}{}",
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
    fn session(&self) -> Handle {
        Session::from_team(self.team.clone(), "lead")
            .unwrap()
            .spawn()
    }
}

fn ask(bot: &str, question: &str) -> (&'static str, Value) {
    ("ask", json!({"bot": bot, "question": question}))
}

fn write(path: &str, content: &str) -> (&'static str, Value) {
    ("write", json!({"path": path, "content": content}))
}

fn read(path: &str) -> (&'static str, Value) {
    ("read", json!({"path": path}))
}

fn message(text: &str) -> Command {
    Command::SendMessage {
        attachments: Vec::new(),
        text: text.into(),
        reasoning: None,
    }
}

async fn send(handle: &mut Handle, command: Command) {
    handle.commands.send(command).await.unwrap();
}

/// The events up to the first that `found` accepts, it included. Fails instead
/// of hanging if it never comes.
async fn until(handle: &mut Handle, found: impl Fn(&Event) -> bool) -> Vec<Event> {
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

async fn finish(handle: &mut Handle) -> Vec<Event> {
    until(handle, Event::ends_turn).await
}

/// Everything that happens before the bots can do nothing more.
async fn settled(handle: &mut Handle) -> Vec<Event> {
    tokio::time::sleep(Duration::from_secs(1)).await;
    std::iter::from_fn(|| handle.events.try_recv().ok()).collect()
}

/// The result of a call of the first bot.
fn result_of<'a>(question: &'a str, events: &'a [Event]) -> impl Fn(&Event) -> bool + 'a {
    let call = events.iter().find_map(|e| match e {
        Event::ToolCallRequested { call, .. } if call.arguments.to_string().contains(question) => {
            Some(call.id.clone())
        }
        _ => None,
    });
    move |e| matches!(e, Event::ToolResult { call_id, .. } if Some(call_id) == call.as_ref())
}

/// `(bots, call id)` of a permission request, however deep.
fn asked(event: &Event) -> Option<(Vec<String>, String)> {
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

fn answer(call_id: &str, allow: bool) -> Command {
    Command::Permission {
        call_id: call_id.into(),
        allow,
    }
}

/// `(content, is error)` of the results in a request, in order.
fn results(messages: &[Message]) -> Vec<(String, bool)> {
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

fn ok(content: &str) -> (String, bool) {
    (content.into(), false)
}

#[tokio::test(start_paused = true)]
async fn two_bots_work_at_the_same_time_each_under_its_call() {
    let f = fixture("two", "yolo");
    let barrier = Arc::new(Barrier::new(2));
    f.script.calls("lead", vec![ask("x", "a"), ask("y", "b")]);
    // Neither answers before both were asked.
    f.script
        .on("x", Gate::Met(barrier.clone()), Reply::Text("from x"));
    f.script.on("y", Gate::Met(barrier), Reply::Text("from y"));
    let mut handle = f.session();
    send(&mut handle, message("go")).await;
    let events = finish(&mut handle).await;

    let calls: Vec<&String> = events
        .iter()
        .filter_map(|e| match e {
            Event::ToolCallRequested { call, .. } => Some(&call.id),
            _ => None,
        })
        .collect();
    for event in &events {
        if let Event::Delegated { bot, call_id, .. } = event {
            let expected = calls[usize::from(bot == "y")];
            assert_eq!(call_id.as_ref(), Some(expected));
        }
    }
    let last = f.script.requests("lead").pop().unwrap();
    assert_eq!(results(&last.messages), [ok("from x"), ok("from y")]);
}

#[tokio::test(start_paused = true)]
async fn a_read_does_not_wait_for_a_bot_asked_before_it() {
    let f = fixture("read", "yolo");
    std::fs::write(f.folder.join("f"), "content").unwrap();
    let held = Arc::new(Semaphore::new(0));
    f.script.calls("lead", vec![ask("x", "slow"), read("f")]);
    f.script
        .on("x", Gate::Held(held.clone()), Reply::Text("late"));
    let mut handle = f.session();
    send(&mut handle, message("go")).await;
    // The read is done while `x` still works.
    let events = until(&mut handle, |e| matches!(e, Event::ToolResult { .. })).await;
    assert!(
        matches!(events.last(), Some(Event::ToolResult { content, .. }) if content == "content")
    );
    held.add_permits(1);
    finish(&mut handle).await;
    // Kept in the order of the calls, not in the order they ended.
    let last = f.script.requests("lead").pop().unwrap();
    assert_eq!(results(&last.messages), [ok("late"), ok("content")]);
}

#[tokio::test(start_paused = true)]
async fn what_follows_a_write_waits_for_it() {
    let f = fixture("order", "strict");
    std::fs::write(f.folder.join("f"), "old").unwrap();
    f.script.calls(
        "lead",
        vec![write("f", "new"), read("f"), ask("x", "check")],
    );
    let mut handle = f.session();
    send(&mut handle, message("go")).await;
    let events = until(&mut handle, |e| asked(e).is_some()).await;
    let (_, call) = asked(events.last().unwrap()).unwrap();
    // While the write waits for the human, neither the read nor `x` start.
    let meanwhile = settled(&mut handle).await;
    assert!(meanwhile.is_empty(), "{meanwhile:#?}");
    assert!(f.script.requests("x").is_empty());
    send(&mut handle, answer(&call, true)).await;
    finish(&mut handle).await;
    let last = f.script.requests("lead").pop().unwrap();
    assert_eq!(results(&last.messages)[1..], [ok("new"), ok("ok")]);
}

#[tokio::test(start_paused = true)]
async fn a_write_does_not_wait_for_a_bot_but_waits_for_the_reads() {
    let f = fixture("write", "yolo");
    std::fs::write(f.folder.join("f"), "old").unwrap();
    let held = Arc::new(Semaphore::new(0));
    f.script
        .calls("lead", vec![ask("x", "slow"), read("f"), write("f", "new")]);
    f.script
        .on("x", Gate::Held(held.clone()), Reply::Text("late"));
    let mut handle = f.session();
    send(&mut handle, message("go")).await;
    for _ in 0..2 {
        until(&mut handle, |e| matches!(e, Event::ToolResult { .. })).await;
    }
    assert_eq!(std::fs::read_to_string(f.folder.join("f")).unwrap(), "new");
    held.add_permits(1);
    finish(&mut handle).await;
    let last = f.script.requests("lead").pop().unwrap();
    // The read saw the file before the write.
    assert_eq!(results(&last.messages)[1], ok("old"));
}

#[tokio::test(start_paused = true)]
async fn the_same_bot_answers_one_request_after_the_other_and_remembers() {
    let f = fixture("same", "yolo");
    let held = Arc::new(Semaphore::new(0));
    f.script
        .calls("lead", vec![ask("x", "first"), ask("x", "second")]);
    f.script
        .on("x", Gate::Held(held.clone()), Reply::Text("one"));
    f.script.text("x", "two");
    let mut handle = f.session();
    send(&mut handle, message("go")).await;
    settled(&mut handle).await;
    assert_eq!(f.script.requests("x").len(), 1);
    held.add_permits(1);
    finish(&mut handle).await;
    let second: Vec<String> = f.script.requests("x")[1]
        .messages
        .iter()
        .map(Message::plain_text)
        .collect();
    assert_eq!(second, ["lead: first", "one", "lead: second"]);
}

#[tokio::test(start_paused = true)]
async fn one_request_at_a_time_reaches_the_human_and_its_answer_the_right_call() {
    let f = fixture("permissions", "strict");
    f.script.calls("lead", vec![ask("x", "a"), ask("y", "b")]);
    for bot in ["x", "y"] {
        f.script.calls(bot, vec![write(&format!("{bot}.txt"), bot)]);
    }
    let mut handle = f.session();
    send(&mut handle, message("go")).await;
    let mut order = Vec::new();
    // Both writes wait: only one is shown until it is answered.
    let mut events = settled(&mut handle).await;
    assert_eq!(
        f.script.requests("x").len() + f.script.requests("y").len(),
        2
    );
    for allow in [false, true] {
        let requests: Vec<_> = events.iter().filter_map(asked).collect();
        assert_eq!(requests.len(), 1, "{events:#?}");
        let (bots, call) = requests[0].clone();
        order.extend(bots);
        send(&mut handle, answer(&call, allow)).await;
        events = settled(&mut handle).await;
    }
    // Both over, the answers of the bots were already received above.
    let ended = events.iter().any(Event::ends_turn);
    if !ended {
        finish(&mut handle).await;
    }
    let writers = order;
    assert_eq!(writers.len(), 2);
    assert!(!f.folder.join(format!("{}.txt", writers[0])).exists());
    assert!(f.folder.join(format!("{}.txt", writers[1])).exists());
    let refused = f.script.requests(&writers[0]).pop().unwrap();
    assert_eq!(
        results(&refused.messages),
        [("refused by the user".into(), true)]
    );
}

#[tokio::test(start_paused = true)]
async fn a_bot_asked_by_a_bot_reaches_the_human_in_turn() {
    let f = fixture("nested", "smart");
    // Writing outside the folder always needs the human.
    let out = f.folder.parent().unwrap().join("out");
    let out = out.to_str().unwrap();
    f.script.calls("lead", vec![ask("x", "a"), write(out, "l")]);
    f.script.calls("x", vec![ask("y", "deeper")]);
    f.script.calls("y", vec![write(out, "y")]);
    let mut handle = f.session();
    send(&mut handle, message("go")).await;
    let mut seen = Vec::new();
    while seen.len() < 2 {
        let events = until(&mut handle, |e| asked(e).is_some()).await;
        let (bots, call) = asked(events.last().unwrap()).unwrap();
        let other = settled(&mut handle).await;
        assert!(other.iter().all(|e| asked(e).is_none()), "{other:#?}");
        seen.push(bots);
        send(&mut handle, answer(&call, false)).await;
    }
    finish(&mut handle).await;
    seen.sort();
    assert_eq!(seen, [vec![], vec!["x".to_owned(), "y".to_owned()]]);
}

#[tokio::test(start_paused = true)]
async fn stopping_keeps_what_is_done_and_stops_the_rest() {
    let f = fixture("cancel", "yolo");
    std::fs::write(f.folder.join("f"), "content").unwrap();
    let held = Arc::new(Semaphore::new(0));
    f.script.calls("lead", vec![ask("x", "slow"), read("f")]);
    f.script
        .on("x", Gate::Held(held.clone()), Reply::Text("never"));
    let mut handle = f.session();
    send(&mut handle, message("go")).await;
    settled(&mut handle).await;
    assert_eq!(f.script.requests("x").len(), 1);
    send(&mut handle, Command::Cancel).await;
    finish(&mut handle).await;
    // Nobody is left to take it.
    held.add_permits(1);
    assert!(settled(&mut handle).await.is_empty());
    assert_eq!(held.available_permits(), 1);

    send(&mut handle, message("next")).await;
    finish(&mut handle).await;
    let last = f.script.requests("lead").pop().unwrap();
    assert_eq!(
        results(&last.messages),
        [("interrupted".into(), true), ok("content")]
    );
}

#[tokio::test(start_paused = true)]
async fn a_stopped_request_leaves_the_next_one_free_to_be_shown() {
    let f = fixture("released", "strict");
    f.script.calls("lead", vec![write("f", "1")]);
    f.script.calls("lead", vec![write("f", "2")]);
    let mut handle = f.session();
    send(&mut handle, message("go")).await;
    until(&mut handle, |e| asked(e).is_some()).await;
    send(&mut handle, Command::Cancel).await;
    finish(&mut handle).await;
    send(&mut handle, message("again")).await;
    until(&mut handle, |e| asked(e).is_some()).await;
}

#[tokio::test(start_paused = true)]
async fn costs_and_tokens_of_bots_at_once_are_each_counted_once() {
    let f = fixture("cost", "yolo");
    let held = Arc::new(Semaphore::new(0));
    f.script.calls("lead", vec![ask("x", "a"), ask("y", "b")]);
    // `y` fails after `x` answered; it had spent for its first step.
    f.script.text("x", "done");
    f.script.calls("y", vec![read("missing")]);
    f.script.on("y", Gate::Held(held.clone()), Reply::Fail);
    let mut handle = f.session();
    send(&mut handle, message("go")).await;
    settled(&mut handle).await;
    held.add_permits(1);
    let events = finish(&mut handle).await;
    let rows = f.store.usage().unwrap();
    assert_eq!(rows.len(), 4);
    let known: i64 = rows.iter().filter_map(|r| r.cost_microusd).sum();
    let Some(Event::MessageEnd {
        usage, cost_usd, ..
    }) = events.last()
    else {
        panic!("{events:#?}");
    };
    assert_eq!(*cost_usd, Some(known as f64 / 1e6), "{rows:#?}");
    // As before: the tokens of a bot that failed are only in the ledger.
    assert_eq!(usage.input_tokens, 300);
}

#[tokio::test(start_paused = true)]
async fn a_window_that_arrives_gets_the_call_the_request_is_about() {
    let f = fixture("window", "smart");
    let out = f.folder.parent().unwrap().join("out");
    let out = out.to_str().unwrap();
    // The request is about a call that was not the last one asked.
    f.script.calls("lead", vec![ask("x", "a"), ask("y", "b")]);
    let held = Arc::new(Semaphore::new(0));
    f.script.calls("x", vec![write(out, "x")]);
    f.script
        .on("y", Gate::Held(held.clone()), Reply::Calls(vec![read("f")]));
    let hub = Hub::new(f.team.clone());
    let id = hub
        .create("lead", Some(f.folder.to_str().unwrap()))
        .unwrap()
        .id;
    let mut window = hub.open(id).unwrap();
    hub.send(id, "go".into(), None).await.unwrap();
    let call = loop {
        if let Some((_, call)) = asked(&window.events.recv().await.unwrap()) {
            break call;
        }
    };
    // `y` then asks for a tool of its own.
    held.add_permits(1);
    tokio::time::sleep(Duration::from_secs(1)).await;
    let arriving = hub.open(id).unwrap();
    let [requested, request] = arriving.pending.as_slice() else {
        panic!("{:#?}", arriving.pending);
    };
    assert_eq!(asked(request).unwrap().1, call);
    let Event::Delegated {
        bot: asking, event, ..
    } = requested
    else {
        panic!("{requested:#?}");
    };
    assert_eq!(asking, "x");
    assert!(
        matches!(event.as_ref(), Event::ToolCallRequested { call: c, .. } if c.id == call),
        "{requested:#?}"
    );
    assert!(hub.answer(id, call, false).await.unwrap());
}

#[tokio::test(start_paused = true)]
async fn undo_takes_back_what_bots_wrote_at_once() {
    let f = fixture("undo", "yolo");
    std::fs::write(f.folder.join("both"), "before").unwrap();
    f.script.calls("lead", vec![ask("x", "a"), ask("y", "b")]);
    let barrier = Arc::new(Barrier::new(2));
    for bot in ["x", "y"] {
        let calls = vec![write("both", bot), write(&format!("{bot}.new"), bot)];
        f.script
            .on(bot, Gate::Met(barrier.clone()), Reply::Calls(calls));
    }
    let hub = Hub::new(f.team.clone());
    let id = hub
        .create("lead", Some(f.folder.to_str().unwrap()))
        .unwrap()
        .id;
    let mut window = hub.open(id).unwrap();
    hub.send(id, "go".into(), None).await.unwrap();
    while !window.events.recv().await.unwrap().ends_turn() {}
    assert!(f.folder.join("x.new").exists() && f.folder.join("y.new").exists());

    let undone = hub.undo(id).unwrap();
    assert_eq!(undone.restored.len(), 4);
    assert!(undone.skipped.is_empty());
    assert_eq!(
        std::fs::read_to_string(f.folder.join("both")).unwrap(),
        "before"
    );
    assert!(!f.folder.join("x.new").exists() && !f.folder.join("y.new").exists());
}

#[tokio::test(start_paused = true)]
async fn messages_sent_meanwhile_wait_for_every_tool_of_the_step() {
    let f = fixture("absorb", "yolo");
    std::fs::write(f.folder.join("f"), "content").unwrap();
    let held = Arc::new(Semaphore::new(0));
    f.script.calls("lead", vec![ask("x", "slow"), read("f")]);
    f.script
        .on("x", Gate::Held(held.clone()), Reply::Text("late"));
    let mut handle = f.session();
    send(&mut handle, message("go")).await;
    let started = until(&mut handle, |e| matches!(e, Event::ToolResult { .. })).await;
    send(&mut handle, message("also")).await;
    let meanwhile = settled(&mut handle).await;
    assert!(
        !meanwhile
            .iter()
            .any(|e| matches!(e, Event::Absorbed { .. }))
    );
    held.add_permits(1);
    let events = until(&mut handle, |e| matches!(e, Event::Absorbed { .. })).await;
    let all: Vec<Event> = started.into_iter().chain(events).collect();
    assert!(all.iter().any(result_of("slow", &all)));
    finish(&mut handle).await;
    let last = f.script.requests("lead").pop().unwrap();
    let tool = last
        .messages
        .iter()
        .rfind(|m| m.role == Role::Tool)
        .unwrap();
    assert!(matches!(tool.content.as_slice(),
        [ContentPart::ToolResult { .. }, ContentPart::ToolResult { .. }, ContentPart::Text { text }]
        if text == "also"));
}
