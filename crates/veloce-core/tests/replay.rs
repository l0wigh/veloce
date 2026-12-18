//! What a window arriving while a turn runs is given: with the history, what a
//! window there from the start has.

mod script;

use std::sync::Arc;
use std::time::Duration;

use script::{Fixture, Gate, Reply, ask, fixture, write};
use serde_json::json;
use tokio::sync::Semaphore;
use veloce_core::hub::{Hub, Opened};
use veloce_proto::{ContentPart, ConversationState, Event, Message, Role};

fn held() -> (Gate, Arc<Semaphore>) {
    let held = Arc::new(Semaphore::new(0));
    (Gate::Held(held.clone()), held)
}

fn start(f: &Fixture) -> (Hub, i64) {
    let hub = Hub::new(f.team.clone());
    let id = hub
        .create("lead", Some(f.folder.to_str().unwrap()))
        .unwrap()
        .id;
    (hub, id)
}

async fn settle() {
    tokio::time::sleep(Duration::from_secs(1)).await;
}

fn drain(window: &mut Opened) -> Vec<Event> {
    std::iter::from_fn(|| window.events.try_recv().ok()).collect()
}

/// One word per event, the bots it comes through first.
fn told(events: &[Event]) -> Vec<String> {
    fn word(event: &Event) -> String {
        match event {
            Event::UserMessage { text, .. } => format!("user {text}"),
            Event::MessageStart { bot, .. } => format!("start {bot}"),
            Event::Delta { text, .. } => format!("text {text}"),
            Event::ToolCallRequested { call, .. } => format!("call {}", call.name),
            Event::ToolResult { .. } => "result".into(),
            Event::PermissionAsked { .. } => "permission".into(),
            Event::AskSent { bot, .. } => format!("sent {bot}"),
            Event::AskAnswered { bot, .. } => format!("answered {bot}"),
            Event::Absorbed { count, .. } => format!("absorbed {count}"),
            Event::Delegated { bot, event, .. } => format!("{bot}: {}", word(event)),
            other => format!("{other:?}"),
        }
    }
    events.iter().map(word).collect()
}

/// The texts of the history, `role text`.
fn said(history: &[Message]) -> Vec<String> {
    let parts = history
        .iter()
        .flat_map(|m| m.content.iter().map(move |p| (m.role, p)));
    parts
        .filter_map(|(role, p)| match p {
            ContentPart::Text { text } => Some(format!("{role:?} {text}")),
            _ => None,
        })
        .collect()
}

#[tokio::test(start_paused = true)]
async fn a_window_arriving_in_the_middle_of_a_text_gets_it_then_the_rest() {
    let f = fixture("replay-text", "yolo");
    f.script.text("lead", "before");
    let rest = Arc::new(Semaphore::new(0));
    let halves = Reply::Halves("one ", "two", rest.clone());
    f.script.on("lead", Gate::Open, halves);
    let (hub, id) = start(&f);
    hub.send(id, "first".into(), None).await.unwrap();
    settle().await;
    let done = hub.open(id).unwrap();
    assert!(done.replay.is_empty(), "{:#?}", done.replay);
    assert_eq!(said(&done.history), ["User first", "Assistant before"]);

    hub.send(id, "go".into(), None).await.unwrap();
    settle().await;
    let mut arriving = hub.open(id).unwrap();
    assert_eq!(
        arriving.conversation.state,
        Some(ConversationState::Running)
    );
    assert_eq!(said(&arriving.history), ["User first", "Assistant before"]);
    assert_eq!(
        told(&arriving.replay),
        ["user go", "start lead", "text one "]
    );

    rest.add_permits(1);
    settle().await;
    let live = told(&drain(&mut arriving));
    assert_eq!(live[0], "text two");
    let after = hub.open(id).unwrap();
    assert!(after.replay.is_empty(), "{:#?}", after.replay);
    assert_eq!(after.conversation.state, Some(ConversationState::Idle));
    assert_eq!(said(&after.history)[2..], ["User go", "Assistant one two"]);
}

#[tokio::test(start_paused = true)]
async fn a_window_sees_the_delegation_and_the_permission_waiting_in_it() {
    let f = fixture("replay-permission", "strict");
    f.script.calls("lead", vec![ask("x", "do")]);
    let out = f.folder.join("new.txt");
    f.script.calls("x", vec![write(out.to_str().unwrap(), "x")]);
    let (hub, id) = start(&f);
    let mut window = hub.open(id).unwrap();
    hub.send(id, "go".into(), None).await.unwrap();
    settle().await;
    let seen = drain(&mut window);
    let arriving = hub.open(id).unwrap();
    assert_eq!(arriving.replay, seen);
    assert_eq!(
        told(&arriving.replay),
        [
            "user go",
            "start lead",
            "call ask",
            "x: start x",
            "x: call write",
            "x: permission"
        ]
    );
    let Some(Event::Delegated { event, .. }) = arriving.replay.last() else {
        panic!("{:#?}", arriving.replay);
    };
    let Event::PermissionAsked {
        call_id,
        expires_at,
        ..
    } = &**event
    else {
        panic!("{event:?}");
    };
    assert!(expires_at.is_some());
    // The start of the call in progress is given with the replay.
    let [(running, started)] = &arriving.started[..] else {
        panic!("{:#?}", arriving.started);
    };
    assert_eq!(
        Some(running),
        arriving.replay.iter().find_map(|e| match e {
            Event::Delegated {
                call_id: Some(c), ..
            } => Some(c),
            _ => None,
        })
    );
    assert!(*started > 0);

    // Answerable from the arriving window; then not shown as waiting anymore,
    // while the tool it allowed is still known.
    assert!(hub.answer(id, call_id.clone(), false).await.unwrap());
    let replay = told(&hub.open(id).unwrap().replay);
    assert!(!replay.contains(&"x: permission".to_owned()), "{replay:?}");
    assert!(replay.contains(&"x: call write".to_owned()), "{replay:?}");
}

#[tokio::test(start_paused = true)]
async fn a_window_sees_a_running_tool_and_the_background_asks() {
    let f = fixture("replay-ask", "yolo");
    let (gate, answer) = held();
    let (wait, done) = held();
    let later = ("ask", json!({"bot": "x", "question": "q", "wait": false}));
    f.script.calls("lead", vec![later, ask("y", "slow")]);
    f.script.on("x", gate, Reply::Text("from x"));
    f.script.on("y", wait, Reply::Text("from y"));
    let (hub, id) = start(&f);
    let mut window = hub.open(id).unwrap();
    hub.send(id, "go".into(), None).await.unwrap();
    settle().await;
    let mut seen = drain(&mut window);
    assert_eq!(hub.open(id).unwrap().replay, seen);

    answer.add_permits(1);
    settle().await;
    seen.extend(drain(&mut window));
    let arriving = hub.open(id).unwrap();
    // The same, the pieces of one text made one.
    assert_eq!(arriving.replay, seen);
    let replay = told(&arriving.replay);
    for expected in ["call ask", "sent x", "x: text from x", "y: start y"] {
        assert!(replay.contains(&expected.to_owned()), "{replay:?}");
    }
    done.add_permits(1);
    settle().await;
    assert!(hub.open(id).unwrap().replay.is_empty());
}

#[tokio::test(start_paused = true)]
async fn messages_sent_during_a_turn_stay_until_their_turn_is_over() {
    let f = fixture("replay-queued", "yolo");
    let (first, go) = held();
    let (second, then) = held();
    f.script.on("lead", first, Reply::Text("a"));
    f.script.on("lead", second, Reply::Text("b"));
    let (hub, id) = start(&f);
    hub.send(id, "one".into(), None).await.unwrap();
    settle().await;
    hub.send(id, "two".into(), None).await.unwrap();
    hub.send(id, "three".into(), None).await.unwrap();
    settle().await;
    assert_eq!(
        told(&hub.open(id).unwrap().replay),
        ["user one", "start lead", "user two", "user three"]
    );

    // The turn did not read them: they make the next one.
    go.add_permits(1);
    settle().await;
    let next = hub.open(id).unwrap();
    assert_eq!(said(&next.history), ["User one", "Assistant a"]);
    assert_eq!(
        told(&next.replay),
        ["user two", "user three", "absorbed 1", "start lead"]
    );
    then.add_permits(1);
    settle().await;
    let after = hub.open(id).unwrap();
    assert!(after.replay.is_empty(), "{:#?}", after.replay);
}

#[tokio::test(start_paused = true)]
async fn nothing_is_left_of_a_stopped_turn() {
    let f = fixture("replay-stop", "yolo");
    let (never, _held) = held();
    f.script.on("lead", never, Reply::Text("a"));
    let (hub, id) = start(&f);
    hub.send(id, "one".into(), None).await.unwrap();
    settle().await;
    hub.cancel(id).await.unwrap();
    settle().await;
    let after = hub.open(id).unwrap();
    assert!(after.replay.is_empty(), "{:#?}", after.replay);
    assert!(after.history.is_empty());
}

/// A turn is stored before the hub learns that it ended: opening at any time
/// must give each message and each reply once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn opening_while_turns_end_gives_everything_once() {
    let f = fixture("replay-race", "yolo");
    let (hub, id) = start(&f);
    let hub = Arc::new(hub);
    for turn in 1..=60 {
        let mut window = hub.open(id).unwrap();
        hub.send(id, format!("m{turn}"), None).await.unwrap();
        let opening = {
            let hub = hub.clone();
            tokio::task::spawn_blocking(move || {
                let mut opened = Vec::new();
                while hub.conversation(id).unwrap().state != Some(ConversationState::Idle) {
                    opened.push(hub.open(id).unwrap());
                }
                opened.push(hub.open(id).unwrap());
                opened
            })
        };
        while !window.events.recv().await.unwrap().ends_turn() {}
        for mut arriving in opening.await.unwrap() {
            let mut events = arriving.replay.clone();
            events.extend(drain(&mut arriving));
            let messages = arriving.history.iter().filter(|m| m.role == Role::User);
            let replies = arriving
                .history
                .iter()
                .filter(|m| m.role == Role::Assistant);
            let sent = events
                .iter()
                .filter(|e| matches!(e, Event::UserMessage { .. }));
            let answered = events.iter().filter(|e| matches!(e, Event::Delta { .. }));
            assert_eq!(
                messages.count() + sent.count(),
                turn,
                "{:#?}",
                told(&events)
            );
            assert_eq!(
                replies.count() + answered.count(),
                turn,
                "{:#?}",
                told(&events)
            );
        }
    }
}

#[tokio::test(start_paused = true)]
async fn the_exchange_with_a_bot_is_given_again_with_the_history_until_deleted() {
    let f = fixture("replay-traces", "yolo");
    f.script.calls("lead", vec![ask("x", "do")]);
    f.script.text("x", "done by x");
    f.script.text("lead", "all done");
    let (hub, id) = start(&f);
    hub.send(id, "go".into(), None).await.unwrap();
    settle().await;
    let after = hub.open(id).unwrap();
    assert!(after.replay.is_empty(), "{:#?}", after.replay);
    // Nothing is running: nothing to date.
    assert!(after.started.is_empty(), "{:#?}", after.started);
    let [trace] = &after.traces[..] else {
        panic!("{:#?}", after.traces);
    };
    assert_eq!(trace.bot, "x");
    assert!(trace.started_ms > 0 && trace.ended_ms >= trace.started_ms);
    let asked: Vec<&str> = after
        .history
        .iter()
        .flat_map(|m| &m.content)
        .filter_map(|p| match p {
            ContentPart::ToolCall(call) => Some(call.id.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(asked, [trace.call_id.as_str()]);
    // Everything but the events of the bot has stayed out.
    let words = told(&trace.events);
    assert_eq!(words.first().map(String::as_str), Some("x: start x"));
    assert!(
        words.contains(&"x: text done by x".to_string()),
        "{words:?}"
    );
    assert!(
        trace
            .events
            .iter()
            .all(|e| matches!(e, Event::Delegated { .. }))
    );
    // Opened again: the same.
    assert_eq!(hub.open(id).unwrap().traces, after.traces);
    hub.delete_conversation(id).await.unwrap();
    let store = f.team.store().unwrap();
    assert!(
        store
            .traces(&veloce_memory::chat_key(id))
            .unwrap()
            .is_empty()
    );
}

#[tokio::test(start_paused = true)]
async fn the_usage_of_a_turn_comes_back_on_its_last_message_until_deleted() {
    let f = fixture("replay-usage", "yolo");
    f.script.text("lead", "one");
    f.script.text("lead", "two");
    let (hub, id) = start(&f);
    hub.send(id, "a".into(), None).await.unwrap();
    settle().await;
    hub.send(id, "b".into(), None).await.unwrap();
    settle().await;
    let after = hub.open(id).unwrap();
    assert_eq!(
        said(&after.history),
        ["User a", "Assistant one", "User b", "Assistant two"]
    );
    // One line per turn, on the answer of its turn.
    let at: Vec<usize> = after
        .notes
        .iter()
        .inspect(|n| assert!(matches!(n.event, Event::MessageEnd { .. }), "{:?}", n.event))
        .map(|n| n.message)
        .collect();
    assert_eq!(at, [1, 3]);
    assert_eq!(hub.open(id).unwrap().notes, after.notes);
    hub.delete_conversation(id).await.unwrap();
    let store = f.team.store().unwrap();
    assert!(
        store
            .notes(&veloce_memory::chat_key(id))
            .unwrap()
            .is_empty()
    );
}

#[tokio::test(start_paused = true)]
async fn a_conversation_without_exchanges_has_no_trace() {
    let f = fixture("replay-no-traces", "yolo");
    f.script.text("lead", "hello");
    let (hub, id) = start(&f);
    hub.send(id, "go".into(), None).await.unwrap();
    settle().await;
    assert!(hub.open(id).unwrap().traces.is_empty());
}
