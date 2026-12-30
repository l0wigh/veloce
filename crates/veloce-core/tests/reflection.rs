//! When a turn is taken stock of, through real turns. Each bot `x` has the model
//! `x` and the light model `light-x`, so that their requests are told apart.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::stream;
use serde_json::{Value, json};
use veloce_core::{Handle, MemoryStore, Session, Team};
use veloce_proto::{Command, Event, ToolCall};
use veloce_providers::{Chunk, ChunkStream, Provider, ProviderError, Request};

/// What a model answers to one request; a text once its queue is empty.
enum Reply {
    Call(&'static str, Value),
    Text(&'static str),
    Fail,
}

use Reply::{Call, Fail, Text};

#[derive(Clone, Default)]
struct Script {
    replies: Arc<Mutex<HashMap<String, VecDeque<Reply>>>>,
    requests: Arc<Mutex<Vec<Request>>>,
}

impl Script {
    fn on(&self, model: &str, replies: impl IntoIterator<Item = Reply>) {
        let mut all = self.replies.lock().unwrap();
        all.entry(model.into()).or_default().extend(replies);
    }

    /// The first request of each pass of `bot`.
    fn passes(&self, bot: &str) -> Vec<Request> {
        let model = format!("light-{bot}");
        let mut requests = self.requests.lock().unwrap().clone();
        requests.retain(|r| r.model == model && r.messages.len() == 1);
        requests
    }
}

impl Provider for Script {
    fn stream(&self, request: Request) -> ChunkStream {
        let mut all = self.replies.lock().unwrap();
        let reply = all.get_mut(&request.model).and_then(VecDeque::pop_front);
        let mut requests = self.requests.lock().unwrap();
        requests.push(request);
        let chunk = match reply.unwrap_or(Text("ok")) {
            Call(name, arguments) => Chunk::ToolCall(ToolCall {
                id: format!("c{}", requests.len()),
                name: name.into(),
                arguments,
            }),
            Text(text) => Chunk::Text(text.into()),
            Fail => {
                let broken = ProviderError::Stream("broken".into());
                return Box::pin(stream::iter([Err(broken)]));
            }
        };
        let done = Chunk::Done {
            usage: Default::default(),
            stop_reason: None,
        };
        Box::pin(stream::iter([Ok(chunk), Ok(done)]))
    }
}

/// A team of bots `(name, reflect_every, policy)`.
fn team(test: &str, bots: &[(&str, u32, &str)]) -> (Team, Script) {
    let root =
        std::env::temp_dir().join(format!("veloce-reflection-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let home = root.join("home");
    std::fs::create_dir_all(home.join("bots")).unwrap();
    std::fs::create_dir_all(root.join("ws")).unwrap();
    std::fs::write(root.join("ws/f"), "content").unwrap();
    std::fs::write(home.join("config.toml"), "[providers.s]\nkind='mock'\n").unwrap();
    for (name, every, policy) in bots {
        let spec = format!(
            "name='{name}'\nprovider='s'\nmodel='{name}'\nlight_model='light-{name}'\n\
             policy='{policy}'\nreflect_every={every}\n\
             tools=['ask','read','write','shell','memory','skills']\n"
        );
        std::fs::write(home.join(format!("bots/{name}.toml")), spec).unwrap();
    }
    let script = Script::default();
    let shared = script.clone();
    let folder = root.join("ws").canonicalize().unwrap();
    let mut team = Team::new(home, None, Some(folder));
    team.attachments = veloce_core::Attachments::new(root.join("cache"));
    team.providers = Arc::new(move |_, _| Ok(Arc::new(shared.clone())));
    team.open_store().unwrap();
    (team, script)
}

/// One bot `a` that only reflects on the turn itself.
fn alone(test: &str, policy: &str) -> (Team, Script) {
    team(test, &[("a", 1000, policy)])
}

fn session(team: &Team) -> Handle {
    Session::from_team(team.clone(), "a").unwrap().spawn()
}

async fn next(handle: &mut Handle) -> Event {
    let event = tokio::time::timeout(Duration::from_secs(30), handle.events.recv());
    event.await.expect("stuck").expect("closed")
}

/// The call a permission is asked for, by this bot or one it consults.
fn asked(event: &Event) -> Option<&str> {
    match event {
        Event::PermissionAsked { call_id, .. } => Some(call_id),
        Event::Delegated { event, .. } => asked(event),
        _ => None,
    }
}

async fn send(handle: &mut Handle, text: &str) {
    let command = Command::SendMessage {
        attachments: Vec::new(),
        text: text.into(),
        reasoning: None,
    };
    handle.commands.send(command).await.unwrap();
}

/// One turn. Permissions get `answers` in order, then are refused.
async fn answering(handle: &mut Handle, answers: &[bool]) -> Vec<Event> {
    send(handle, "go").await;
    let mut answers = answers.iter();
    let mut events = Vec::new();
    loop {
        let event = next(handle).await;
        if let Some(call_id) = asked(&event) {
            let command = Command::Permission {
                call_id: call_id.into(),
                allow: answers.next().copied().unwrap_or(false),
            };
            handle.commands.send(command).await.unwrap();
        }
        let end = event.ends_turn();
        events.push(event);
        if end {
            return events;
        }
    }
}

/// One turn that must succeed.
async fn say(handle: &mut Handle) {
    let events = answering(handle, &[]).await;
    done(&events);
}

fn done(events: &[Event]) {
    let last = events.last();
    assert!(
        matches!(last, Some(Event::MessageEnd { .. })),
        "{events:#?}"
    );
}

fn read(path: &str) -> Reply {
    Call("read", json!({"path": path}))
}

fn reads(n: usize) -> impl Iterator<Item = Reply> {
    (0..n).map(|_| read("f"))
}

fn skill(name: &str) -> Reply {
    Call(
        "skill_write",
        json!({"name": name, "description": "d", "content": "c"}),
    )
}

fn fact(text: &str) -> Reply {
    Call("memory_save", json!({"text": text}))
}

#[tokio::test]
async fn fifteen_steps_make_a_long_turn_and_fourteen_do_not() {
    // Tool steps; the last answer is one more.
    for (calls, passes) in [(13, 0), (14, 1)] {
        let (team, script) = alone(&format!("steps-{calls}"), "yolo");
        script.on("a", reads(calls));
        say(&mut session(&team)).await;
        assert_eq!(script.passes("a").len(), passes, "{calls} calls");
    }
}

#[tokio::test]
async fn an_error_overcome_takes_two_real_failures_of_a_tool() {
    let write = || Call("write", json!({"path": "w", "content": "x"}));
    let ko = || read("missing");
    let cases: [(&str, Vec<Reply>, &[bool], usize); 4] = [
        ("two-failures", vec![ko(), ko(), read("f")], &[], 1),
        ("one-failure", vec![ko(), read("f")], &[], 0),
        (
            "two-refusals",
            vec![write(), write(), write()],
            &[false, false, true],
            0,
        ),
        ("never-succeeds", vec![ko(), ko(), ko()], &[], 0),
    ];
    for (name, calls, answers, passes) in cases {
        let (team, script) = alone(name, "strict");
        script.on("a", calls);
        let events = answering(&mut session(&team), answers).await;
        done(&events);
        let permissions = events.iter().filter(|e| asked(e).is_some()).count();
        assert_eq!(permissions, answers.len(), "{name}");
        assert_eq!(script.passes("a").len(), passes, "{name}");
    }
}

#[tokio::test]
async fn a_short_turn_waits_for_the_rank_of_its_message() {
    let (team, script) = team("rank", &[("a", 3, "yolo")]);
    let mut handle = session(&team);
    for (rank, passes) in [(1, 0), (2, 0), (3, 1), (4, 1), (5, 1), (6, 2)] {
        say(&mut handle).await;
        assert_eq!(script.passes("a").len(), passes, "message {rank}");
    }
}

#[tokio::test]
async fn never_with_reflect_every_at_zero() {
    let (team, script) = team("zero", &[("a", 0, "yolo")]);
    let ko = || read("missing");
    script.on("a", [ko(), ko()].into_iter().chain(reads(13)));
    say(&mut session(&team)).await;
    assert!(script.passes("a").is_empty());
}

#[tokio::test]
async fn what_the_turn_recorded_itself_cancels_the_pass() {
    let invalid = || Call("memory_save", json!({}));
    // The last column answers the permission, if one is asked.
    let cases: [(&str, &str, Reply, Option<bool>, usize); 6] = [
        ("memory-saved", "yolo", fact("tea"), None, 0),
        ("skill-written", "yolo", skill("deploy"), None, 0),
        ("memory-failed", "yolo", invalid(), None, 1),
        ("skill-failed", "yolo", skill("veloce-x"), None, 1),
        ("memory-refused", "strict", fact("tea"), Some(false), 1),
        ("skill-refused", "strict", skill("deploy"), Some(false), 1),
    ];
    for (name, policy, call, answer, passes) in cases {
        let (team, script) = alone(name, policy);
        script.on("a", [call].into_iter().chain(reads(13)));
        let answers: Vec<bool> = answer.into_iter().collect();
        let events = answering(&mut session(&team), &answers).await;
        done(&events);
        let permissions = events.iter().filter(|e| asked(e).is_some()).count();
        assert_eq!(permissions, answers.len(), "{name}");
        assert_eq!(script.passes("a").len(), passes, "{name}");
    }
}

#[tokio::test]
async fn every_reason_at_once_makes_one_pass() {
    let (team, script) = team("all", &[("a", 1, "yolo")]);
    let ko = || read("missing");
    script.on("a", [ko(), ko()].into_iter().chain(reads(13)));
    say(&mut session(&team)).await;
    assert_eq!(script.passes("a").len(), 1);
    let requests = script.requests.lock().unwrap();
    let light = requests.iter().filter(|r| r.model == "light-a");
    assert_eq!(light.count(), 1);
}

#[tokio::test]
async fn a_bot_called_on_reflects_on_its_own_turn_under_its_own_policy() {
    let ko = || read("missing");
    let long: Vec<Reply> = reads(14).collect();
    let overcome = vec![ko(), ko(), read("f")];
    for (name, turn, policy) in [
        ("long", long, "yolo"),
        ("overcome", overcome, "yolo"),
        ("strict", reads(14).collect(), "strict"),
    ] {
        let bots = [("a", 1000, "yolo"), ("b", 1000, policy)];
        let (team, script) = team(&format!("called-{name}"), &bots);
        script.on("a", [Call("ask", json!({"bot": "b", "question": "q"}))]);
        script.on("b", turn);
        let lesson = json!({"text": "learned by b", "scope": "me"});
        script.on("light-b", [Call("memory_save", lesson)]);
        let events = answering(&mut session(&team), &[]).await;
        done(&events);

        assert!(script.passes("a").is_empty(), "{name}");
        let passes = script.passes("b");
        assert_eq!(passes.len(), 1, "{name}");
        let said = passes[0].messages[0].plain_text();
        assert!(said.starts_with("bot a: a: q\n"), "{said}");

        let store = team.store.clone().unwrap();
        let saved = |bot| store.list(&team.scopes(bot)).unwrap();
        assert!(saved("a").is_empty(), "{name}");
        let permissions = events.iter().filter(|e| asked(e).is_some()).count();
        if policy == "strict" {
            // Asked through the caller, and refused.
            assert_eq!(permissions, 1);
            assert!(saved("b").is_empty());
        } else {
            assert_eq!(permissions, 0);
            let saved = saved("b");
            assert_eq!(saved.len(), 1, "{name}");
            assert_eq!(
                (&*saved[0].scope, &*saved[0].text),
                ("bot:b", "learned by b")
            );
        }
    }
}

#[tokio::test]
async fn a_pass_after_errors_sees_no_result_of_a_tool_or_of_a_bot() {
    const MARKER: &str = "MARKER-7f3a9c";
    let bots = [("a", 1000, "yolo"), ("b", 1000, "yolo")];
    let (team, script) = team("marker", &bots);
    let folder = team.folder.clone().unwrap();
    std::fs::write(folder.join("secret"), MARKER).unwrap();
    let sh = |line: &str| Call("shell", json!({"command": line}));
    let ko = || sh("cat secret; exit 1");
    script.on(
        "a",
        [
            ko(),
            ko(),
            sh("cat secret"),
            read("secret"),
            Call("ask", json!({"bot": "b", "question": "q"})),
            Call("ask", json!({"bot": "b", "question": "q2", "wait": false})),
        ],
    );
    script.on("b", [Text(MARKER), Text(MARKER)]);
    say(&mut session(&team)).await;

    // The turn itself had all of it: tool results, waited answer and later one.
    let requests = script.requests.lock().unwrap().clone();
    let turn = requests.iter().rfind(|r| r.model == "a").unwrap();
    let turn = serde_json::to_string(&turn.messages).unwrap();
    assert!(turn.matches(MARKER).count() >= 6, "{turn}");

    let passes = script.passes("a");
    assert_eq!(passes.len(), 1);
    let said = passes[0].messages[0].plain_text();
    assert_eq!(said.matches("-> failed").count(), 2, "{said}");
    for request in requests.iter().filter(|r| r.model == "light-a") {
        let sent = serde_json::to_string(&request.messages).unwrap();
        assert!(!sent.contains(MARKER), "{sent}");
        assert!(!request.system.contains(MARKER), "{}", request.system);
    }
}

#[tokio::test]
async fn no_pass_after_a_turn_the_human_stops() {
    // Both a long turn and a message of the right rank.
    let (team, script) = team("cancel", &[("a", 1, "strict")]);
    let write = Call("write", json!({"path": "w", "content": "x"}));
    script.on("a", reads(15).chain([write]));
    let mut handle = session(&team);
    send(&mut handle, "go").await;
    loop {
        let event = next(&mut handle).await;
        if asked(&event).is_some() {
            handle.commands.send(Command::Cancel).await.unwrap();
        } else if event.ends_turn() {
            assert!(matches!(event, Event::Cancelled { .. }), "{event:?}");
            break;
        }
    }
    assert!(script.passes("a").is_empty());
}

#[tokio::test]
async fn no_pass_after_a_turn_in_error_nor_its_steps_in_the_next_one() {
    let (team, script) = alone("error", "yolo");
    script.on("a", reads(15).chain([Fail]));
    let mut handle = session(&team);
    let events = answering(&mut handle, &[]).await;
    assert!(matches!(events.last(), Some(Event::Error { .. })));
    assert!(script.passes("a").is_empty());

    say(&mut handle).await;
    assert!(script.passes("a").is_empty());
}

#[tokio::test]
async fn a_turn_does_not_count_what_an_earlier_one_did() {
    let ko = || read("missing");
    // The first turn, and how many passes it makes alone.
    let cases: [(&str, Vec<Reply>, Vec<Reply>, usize); 3] = [
        ("after-long", reads(14).collect(), vec![], 1),
        ("steps-apart", reads(13).collect(), reads(13).collect(), 0),
        ("failures-apart", vec![ko(), ko()], vec![read("f")], 0),
    ];
    for (name, first, second, passes) in cases {
        let (team, script) = alone(name, "yolo");
        let mut handle = session(&team);
        for turn in [first, second] {
            script.on("a", turn);
            say(&mut handle).await;
            assert_eq!(script.passes("a").len(), passes, "{name}");
        }
    }
}
