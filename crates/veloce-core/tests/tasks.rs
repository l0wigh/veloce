//! The durable tickets: interrupted when the server that ran them is gone,
//! listed per conversation, numbered without reuse. And their behavior on a
//! server that keeps the registry: an ask with `wait: false` outlives its
//! turn, and any turn of the conversation can read or stop it.

mod script;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use script::*;
use serde_json::{Value, json};
use tokio::sync::Semaphore;
use veloce_core::hub::Hub;
use veloce_core::{Handle, Session, Store, TaskStore, Team};
use veloce_proto::{ContentPart, Conversation, Event, Role, TaskState};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("veloce-core-tasks-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn opened(name: &str) -> Arc<Store> {
    let mut team = Team::new(scratch(name), None, None);
    team.open_store().unwrap()
}

#[test]
fn a_running_ticket_is_interrupted_when_the_registry_opens() {
    let store = opened("interrupt");
    let tasks = TaskStore::open(store.clone()).unwrap();
    let running = tasks.insert(1, "a", "b", "ask", "a question").unwrap();
    let done = tasks.insert(1, "a", "b", "ask", "another").unwrap();
    tasks
        .set_state(
            done.id,
            TaskState::Done,
            Some("an answer".into()),
            Some(false),
        )
        .unwrap();
    assert_eq!(tasks.list(1).unwrap()[0].state, TaskState::Running);

    // The server that ran them is gone: the registry is opened again.
    drop(tasks);
    let reopened = TaskStore::open(store).unwrap();
    let listed = reopened.list(1).unwrap();
    assert_eq!(listed[0].id, running.id);
    assert_eq!(listed[0].state, TaskState::Interrupted);
    assert!(listed[0].ended.is_some());
    // What was over stays over, with its result.
    assert_eq!(listed[1].state, TaskState::Done);
    assert_eq!(listed[1].result.as_deref(), Some("an answer"));
}

#[test]
fn tickets_are_listed_per_conversation_and_numbers_are_never_reused() {
    let store = opened("list");
    let tasks = TaskStore::open(store.clone()).unwrap();
    let first = tasks.insert(1, "a", "b", "ask", "one").unwrap();
    let second = tasks.insert(2, "a", "c", "subagent", "two").unwrap();
    let third = tasks.insert(1, "a", "b", "ask", "three").unwrap();
    // One global numbering: one more than the largest known.
    assert_eq!((first.id, second.id, third.id), (1, 2, 3));

    // Each conversation sees its own, the oldest first.
    let mine = tasks.list(1).unwrap();
    assert_eq!(
        mine.iter().map(|t| t.id).collect::<Vec<_>>(),
        [first.id, third.id]
    );
    assert_eq!(mine[0].target, "b");
    assert_eq!(tasks.list(2).unwrap().len(), 1);
    assert!(tasks.list(3).unwrap().is_empty());

    // A server that starts again keeps the numbering: never reused.
    drop(tasks);
    let reopened = TaskStore::open(store).unwrap();
    assert_eq!(reopened.insert(1, "a", "b", "ask", "four").unwrap().id, 4);
}

/// A fixture whose team keeps the registry of durable tickets, and the
/// conversation of `lead` in it.
fn durable(test: &str, policy: &str) -> (Fixture, Arc<TaskStore>, Conversation) {
    let mut f = fixture(test, policy);
    let tasks = Arc::new(TaskStore::open(f.store.clone()).unwrap());
    f.team.tasks = Some(tasks.clone());
    let conversation = f.team.conversation("lead", true).unwrap();
    (f, tasks, conversation)
}

/// An `ask` that does not wait for the bot called.
fn later(bot: &str, question: &str) -> (&'static str, Value) {
    (
        "ask",
        json!({"bot": bot, "question": question, "wait": false}),
    )
}

/// A fixture whose team keeps the registry, and whose `lead` can also run
/// shell commands in the background.
fn durable_shell(test: &str, policy: &str) -> (Fixture, Arc<TaskStore>, Conversation) {
    let mut f = fixture(test, policy);
    let home = f.folder.parent().unwrap().join("home");
    let spec = format!(
        "name='lead'\nprovider='s'\nmodel='lead'\npolicy='{policy}'\n\
         tools=['ask','read','shell']\n"
    );
    std::fs::write(home.join("bots/lead.toml"), spec).unwrap();
    let tasks = Arc::new(TaskStore::open(f.store.clone()).unwrap());
    f.team.tasks = Some(tasks.clone());
    let conversation = f.team.conversation("lead", true).unwrap();
    (f, tasks, conversation)
}

/// A `shell` command that runs in the background.
fn behind(command: &str) -> (&'static str, Value) {
    ("shell", json!({"command": command, "wait": false}))
}

/// A `job` call on a ticket.
fn job(ticket: u32, stop: bool) -> (&'static str, Value) {
    ("job", json!({"ticket": ticket, "stop": stop}))
}

/// A reply held until the test releases it.
fn held() -> (Arc<Semaphore>, Gate) {
    let held = Arc::new(Semaphore::new(0));
    (held.clone(), Gate::Held(held))
}

/// Waits until `found` holds, in real time.
async fn wait_for(mut found: impl FnMut() -> bool) {
    tokio::time::timeout(Duration::from_secs(10), async {
        while !found() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("never happened");
}

#[tokio::test(start_paused = true)]
async fn a_durable_ask_outlives_its_turn_and_answers_at_the_next_one() {
    let (f, tasks, conversation) = durable("durable-outlives", "yolo");
    let (held, gate) = held();
    f.script.calls("lead", vec![later("x", "a question")]);
    f.script.text("lead", "on it");
    f.script.on("x", gate, Reply::Text("found"));
    let mut handle = Session::resume(f.team.clone(), &conversation)
        .unwrap()
        .spawn();

    // The turn ends without waiting: the ticket stays running, and nothing
    // says it was stopped before answering.
    send(&mut handle, message("go")).await;
    let events = finish(&mut handle).await;
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Event::AskSent { ticket: 1, bot, .. } if bot == "x")),
        "{events:#?}"
    );
    let listed = tasks.list(conversation.id).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].state, TaskState::Running);
    assert_eq!(listed[0].result, None);
    for request in f.script.requests("lead") {
        assert!(
            !request
                .messages
                .iter()
                .flat_map(|m| &m.content)
                .any(|p| matches!(p, ContentPart::Answer { .. })),
            "{request:?}"
        );
    }

    // No turn runs: the answer is written in the registry, shown to nobody.
    held.add_permits(1);
    let meanwhile = settled(&mut handle).await;
    assert!(
        !meanwhile
            .iter()
            .any(|e| matches!(e, Event::AskAnswered { .. })),
        "{meanwhile:#?}"
    );
    let listed = tasks.list(conversation.id).unwrap();
    assert_eq!(listed[0].state, TaskState::Done);
    assert_eq!(listed[0].result.as_deref(), Some("found"));
    assert_eq!(listed[0].is_error, Some(false));

    // The next turn is told of the answer at its start, in ticket order.
    f.script.text("lead", "thanks");
    send(&mut handle, message("next")).await;
    let events = finish(&mut handle).await;
    assert!(
        events.iter().any(
            |e| matches!(e, Event::AskAnswered { ticket: 1, content, .. } if content == "found")
        ),
        "{events:#?}"
    );
    let last = f.script.requests("lead").pop().unwrap();
    assert!(
        last.messages.iter().flat_map(|m| &m.content).any(
            |p| matches!(p, ContentPart::Answer { ticket: 1, content, .. } if content == "found")
        ),
        "{last:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn the_plan_mode_is_told_to_a_turn_that_starts_with_an_answer() {
    let (f, _tasks, conversation) = durable("durable-plan", "yolo");
    let (held, gate) = held();
    f.script.calls("lead", vec![later("x", "a question")]);
    f.script.text("lead", "on it");
    f.script.on("x", gate, Reply::Text("found"));
    let mut handle = Session::resume(f.team.clone(), &conversation)
        .unwrap()
        .spawn();
    send(&mut handle, message("go")).await;
    finish(&mut handle).await;
    held.add_permits(1);
    settled(&mut handle).await;

    // The human switches to the plan mode meanwhile.
    let Handle {
        commands,
        mut events,
    } = handle;
    drop(commands);
    while events.recv().await.is_some() {}
    // Closed, once its task is over.
    tokio::time::sleep(Duration::from_secs(1)).await;
    f.store.set_plan(conversation.id, true).unwrap();
    let conversation = f.store.conversation(conversation.id).unwrap().unwrap();
    let mut handle = Session::resume(f.team.clone(), &conversation)
        .unwrap()
        .spawn();
    f.script
        .calls("lead", vec![("read", json!({"path": "a.txt"}))]);
    f.script.text("lead", "seen");
    send(&mut handle, message("next")).await;
    finish(&mut handle).await;
    // At each step of the turn, on the message of the human.
    let requests = f.script.requests("lead");
    for request in &requests[requests.len() - 2..] {
        let user = request.messages.iter().rfind(|m| m.role == Role::User);
        let told = user.unwrap().content.iter().any(
            |p| matches!(p, ContentPart::Text { text } if text.starts_with("Plan mode is on:")),
        );
        assert!(told, "{request:?}");
        let answered = (request.messages.iter().flat_map(|m| &m.content))
            .any(|p| matches!(p, ContentPart::Answer { .. }));
        assert!(answered, "{request:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_later_turn_reads_and_stops_a_durable_ticket() {
    let (f, tasks, conversation) = durable("durable-stop", "yolo");
    let (held, gate) = held();
    f.script.calls("lead", vec![later("x", "a question")]);
    f.script.text("lead", "on it");
    f.script.on("x", gate, Reply::Text("found"));
    let mut handle = Session::resume(f.team.clone(), &conversation)
        .unwrap()
        .spawn();
    send(&mut handle, message("go")).await;
    finish(&mut handle).await;
    assert_eq!(
        tasks.list(conversation.id).unwrap()[0].state,
        TaskState::Running
    );

    // A new turn reads the ticket the earlier turn left running.
    f.script.calls("lead", vec![("job", json!({"ticket": 1}))]);
    f.script.text("lead", "seen");
    send(&mut handle, message("check")).await;
    let events = finish(&mut handle).await;
    let read = events.iter().find_map(|e| match e {
        Event::ToolResult {
            content,
            is_error: false,
            ..
        } => Some(content.clone()),
        _ => None,
    });
    assert!(read.unwrap().contains("still working"), "{events:#?}");

    // Another turn stops it: the registry says stopped.
    f.script
        .calls("lead", vec![("job", json!({"ticket": 1, "stop": true}))]);
    f.script.text("lead", "stopped");
    send(&mut handle, message("stop it")).await;
    finish(&mut handle).await;
    let listed = tasks.list(conversation.id).unwrap();
    assert_eq!(listed[0].state, TaskState::Stopped);
    assert_eq!(listed[0].result.as_deref(), Some("stopped on request"));

    // The abort really cut the delegated turn: releasing it changes nothing.
    held.add_permits(1);
    settled(&mut handle).await;
    let listed = tasks.list(conversation.id).unwrap();
    assert_eq!(listed[0].state, TaskState::Stopped);
    assert_eq!(listed[0].result.as_deref(), Some("stopped on request"));
}

#[tokio::test(start_paused = true)]
async fn a_ticket_of_another_conversation_is_refused() {
    let (f, tasks, conversation) = durable("durable-refused", "yolo");
    let (held, gate) = held();
    f.script.calls("lead", vec![later("y", "a question")]);
    f.script.text("lead", "on it");
    f.script.on("y", gate, Reply::Text("found"));
    let mut handle = Session::resume(f.team.clone(), &conversation)
        .unwrap()
        .spawn();
    send(&mut handle, message("go")).await;
    finish(&mut handle).await;
    assert_eq!(
        tasks.list(conversation.id).unwrap()[0].state,
        TaskState::Running
    );

    // Another bot, in another conversation: `job` refuses the ticket.
    let other = f.team.conversation("x", true).unwrap();
    f.script.calls("x", vec![("job", json!({"ticket": 1}))]);
    f.script.text("x", "never mind");
    let mut handle = Session::resume(f.team.clone(), &other).unwrap().spawn();
    send(&mut handle, message("go")).await;
    let events = finish(&mut handle).await;
    assert!(
        events.iter().any(|e| matches!(e, Event::ToolResult { content, is_error: true, .. } if content.contains("another conversation"))),
        "{events:#?}"
    );
    // The ticket is untouched.
    assert_eq!(
        tasks.list(conversation.id).unwrap()[0].state,
        TaskState::Running
    );
    held.add_permits(1);
    settled(&mut handle).await;
}

#[tokio::test(start_paused = true)]
async fn a_background_permission_is_refused_at_its_expiry() {
    let (f, tasks, conversation) = durable("durable-permission", "strict");
    let (held, gate) = held();
    f.script.calls("lead", vec![later("x", "a question")]);
    f.script.text("lead", "on it");
    // Once released, x tries to write outside the project.
    f.script
        .on("x", gate, Reply::Calls(vec![write("../out.txt", "x")]));
    f.script.text("x", "could not write");
    let mut handle = Session::resume(f.team.clone(), &conversation)
        .unwrap()
        .spawn();
    send(&mut handle, message("go")).await;
    finish(&mut handle).await;

    // No turn runs: the permission request is shown to nobody.
    held.add_permits(1);
    let seen = settled(&mut handle).await;
    assert!(
        !seen
            .iter()
            .any(|e| matches!(e, Event::PermissionAsked { .. })),
        "{seen:#?}"
    );

    // Nobody answers: at the expiry the request is refused, and x goes on.
    tokio::time::advance(Duration::from_secs(601)).await;
    let seen = settled(&mut handle).await;
    assert!(
        !seen
            .iter()
            .any(|e| matches!(e, Event::PermissionAsked { .. })),
        "{seen:#?}"
    );
    assert!(!f.folder.join("../out.txt").exists());
    let requests = f.script.requests("x");
    assert_eq!(requests.len(), 2, "{requests:#?}");
    assert!(
        results(&requests[1].messages)
            .iter()
            .any(|(_, is_error)| *is_error),
        "{requests:#?}"
    );
    let listed = tasks.list(conversation.id).unwrap();
    assert_eq!(listed[0].state, TaskState::Done);
    assert_eq!(listed[0].result.as_deref(), Some("could not write"));
}

#[tokio::test]
async fn a_restart_replays_the_kept_input_and_can_be_stopped() {
    let (f, tasks, conversation) = durable("durable-restart", "yolo");
    let old = tasks
        .insert(conversation.id, "lead", "x", "ask", "the original question")
        .unwrap();
    tasks
        .set_state(
            old.id,
            TaskState::Done,
            Some("an answer".into()),
            Some(false),
        )
        .unwrap();
    let hub = Hub::new(f.team.clone());
    let (held, gate) = held();
    f.script.on("x", gate, Reply::Text("replayed"));

    // The restart is a new ticket, and replays the kept input server side.
    let new = hub.restart_task(conversation.id, old.id).await.unwrap();
    assert_ne!(new.id, old.id);
    assert_eq!(new.state, TaskState::Running);
    wait_for(|| !f.script.requests("x").is_empty()).await;
    let requests = f.script.requests("x");
    assert_eq!(requests.len(), 1, "{requests:#?}");
    assert!(
        requests[0]
            .messages
            .last()
            .unwrap()
            .plain_text()
            .contains("the original question"),
        "{requests:#?}"
    );

    // Its reply is held: the hub stops the ticket, and the work is really cut.
    let stopped = hub.stop_task(conversation.id, new.id).unwrap();
    assert_eq!(stopped.state, TaskState::Stopped);
    held.add_permits(1);
    tokio::time::sleep(Duration::from_millis(50)).await;
    let listed = tasks.list(conversation.id).unwrap();
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0].id, old.id);
    assert_eq!(listed[0].state, TaskState::Done);
    assert_eq!(listed[1].id, new.id);
    assert_eq!(listed[1].state, TaskState::Stopped);
    assert_eq!(listed[1].result.as_deref(), Some("stopped on request"));
}

#[tokio::test]
async fn a_durable_ticket_and_a_background_command_never_share_a_number() {
    let (f, tasks, conversation) = durable_shell("collision", "yolo");
    let (_held, gate) = held();
    // The command ends only when the test writes the file `go`.
    let go = f.folder.join("go");
    let line = format!(
        "while [ ! -e '{go}' ]; do sleep 0.01; done; echo shell-done",
        go = go.display()
    );
    // One turn: a durable ask, a background command, then `job` on both.
    f.script.calls("lead", vec![later("x", "a question")]);
    f.script.calls("lead", vec![behind(&line)]);
    f.script.calls("lead", vec![job(1, true), job(2, false)]);
    f.script.text("lead", "on it");
    f.script.text("lead", "still on it");
    f.script.on("x", gate, Reply::Text("found"));
    let mut handle = Session::resume(f.team.clone(), &conversation)
        .unwrap()
        .spawn();
    send(&mut handle, message("go")).await;

    // The durable ask is ticket 1, the command of the same turn ticket 2:
    // one numbering space, so the two never collide.
    let mut events = until(&mut handle, |e| {
        matches!(
            e,
            Event::AskSent {
                command: Some(_),
                ..
            }
        )
    })
    .await;
    let sent: Vec<(u32, String, bool)> = events
        .iter()
        .filter_map(|e| match e {
            Event::AskSent {
                ticket,
                bot,
                command,
                ..
            } => Some((*ticket, bot.clone(), command.is_some())),
            _ => None,
        })
        .collect();
    assert_eq!(
        sent,
        [(1, "x".to_owned(), false), (2, String::new(), true)],
        "{events:#?}"
    );

    // `job` on the durable ticket stops it, not the command; `job` on the
    // command's ticket reads the command, still running.
    events.extend(
        until(&mut handle, |e| {
            matches!(e, Event::AskAnswered { ticket: 1, .. })
        })
        .await,
    );
    let results: Vec<&str> = events
        .iter()
        .filter_map(|e| match e {
            Event::ToolResult { content, .. } => Some(content.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        results.iter().any(|r| r.contains("#1: x is stopped")),
        "{results:?}"
    );
    assert!(
        results.iter().any(|r| r.contains("#2 running for")),
        "{results:?}"
    );
    let listed = tasks.list(conversation.id).unwrap();
    assert_eq!(listed.len(), 1, "{listed:#?}");
    assert_eq!(listed[0].id, 1);
    assert_eq!(listed[0].state, TaskState::Stopped);
    assert_eq!(listed[0].result.as_deref(), Some("stopped on request"));

    // The answer of the durable ticket did not pass for the command's: the
    // turn still waits for the command, whose answer has not come.
    let meanwhile = settled(&mut handle).await;
    assert!(!meanwhile.iter().any(|e| e.ends_turn()), "{meanwhile:#?}");
    assert!(
        !meanwhile
            .iter()
            .any(|e| matches!(e, Event::AskAnswered { ticket: 2, .. })),
        "{meanwhile:#?}"
    );

    // The command ends when told: its answer is ticket 2's, and the turn ends.
    std::fs::write(&go, "").unwrap();
    events.extend(finish(&mut handle).await);
    assert!(
        events.iter().any(|e| matches!(
            e,
            Event::AskAnswered { ticket: 2, content, .. } if content.contains("shell-done")
        )),
        "{events:#?}"
    );
    let last = f.script.requests("lead").pop().unwrap();
    let answers: Vec<(u32, String)> = last
        .messages
        .iter()
        .flat_map(|m| &m.content)
        .filter_map(|p| match p {
            ContentPart::Answer {
                ticket, content, ..
            } => Some((*ticket, content.clone())),
            _ => None,
        })
        .collect();
    assert!(
        answers
            .iter()
            .any(|(t, c)| *t == 1 && c.contains("stopped on request")),
        "{answers:?}"
    );
    assert!(
        answers
            .iter()
            .any(|(t, c)| *t == 2 && c.contains("shell-done")),
        "{answers:?}"
    );
    // The command was never registered: only the durable ticket is.
    assert_eq!(tasks.list(conversation.id).unwrap().len(), 1);
}

/// What an open conversation shows, on a server.
fn pulse(hub: &Hub, id: i64) -> veloce_proto::Pulse {
    let mut all = hub.pulses();
    all.retain(|p| p.conversation == id);
    all.pop().expect("the conversation is open")
}

#[tokio::test(start_paused = true)]
async fn a_background_permission_is_shown_and_answered_once_the_turn_is_over() {
    let (f, tasks, conversation) = durable("durable-asked", "strict");
    let id = conversation.id;
    let hub = Hub::new(f.team.clone());
    let mut notices = hub.notices();
    let (held, gate) = held();
    f.script.calls("lead", vec![later("x", "a question")]);
    f.script.text("lead", "on it");
    f.script
        .on("x", gate, Reply::Calls(vec![write("out.txt", "written")]));
    f.script.text("x", "all done");
    hub.send(id, "go".into(), None).await.unwrap();
    wait_for(|| hub.conversation(id).unwrap().unread).await;
    hub.read(id).unwrap();
    while notices.try_recv().is_ok() {}
    assert_eq!(pulse(&hub, id).calls.len(), 1);

    // The turn is over: the request shows in the pulse, with what is asked and
    // by whom, and nothing wakes the human.
    held.add_permits(1);
    wait_for(|| pulse(&hub, id).permission.is_some()).await;
    let asked = pulse(&hub, id).permission.unwrap();
    assert_eq!(asked.bot.as_deref(), Some("x"));
    assert_eq!(asked.arguments.unwrap()["content"], "written");
    assert!(asked.expires_at.is_some());
    assert!(notices.try_recv().is_err());

    // Only the conversation it belongs to answers it.
    let other = hub.create("lead", None).unwrap().id;
    let answered = hub.answer(other, asked.call_id.clone(), true).await;
    assert!(!answered.unwrap());
    assert!(hub.answer(id, asked.call_id.clone(), true).await.unwrap());
    assert!(pulse(&hub, id).permission.is_none());
    assert!(!hub.answer(id, asked.call_id, true).await.unwrap());

    // Over: no longer shown at work, and the conversation has something to read.
    wait_for(|| tasks.list(id).unwrap()[0].state == TaskState::Done).await;
    wait_for(|| hub.conversation(id).unwrap().unread).await;
    assert_eq!(
        std::fs::read_to_string(f.folder.join("out.txt")).unwrap(),
        "written"
    );
    assert!(pulse(&hub, id).calls.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_stopped_ticket_no_longer_asks_and_says_nothing_new() {
    let (f, tasks, conversation) = durable("durable-asked-stop", "strict");
    let id = conversation.id;
    let hub = Hub::new(f.team.clone());
    let (held, gate) = held();
    f.script.calls("lead", vec![later("x", "a question")]);
    f.script.text("lead", "on it");
    f.script
        .on("x", gate, Reply::Calls(vec![write("out.txt", "written")]));
    hub.send(id, "go".into(), None).await.unwrap();
    wait_for(|| hub.conversation(id).unwrap().unread).await;
    hub.read(id).unwrap();
    held.add_permits(1);
    wait_for(|| pulse(&hub, id).permission.is_some()).await;
    let call = pulse(&hub, id).permission.unwrap().call_id;

    let ticket = tasks.list(id).unwrap()[0].id;
    hub.stop_task(id, ticket).unwrap();
    wait_for(|| pulse(&hub, id).permission.is_none()).await;
    assert!(!hub.answer(id, call, true).await.unwrap());
    assert!(!hub.conversation(id).unwrap().unread);
    assert!(!f.folder.join("out.txt").exists());
}

/// Whether a request holds the answer of a ticket.
fn answered(requests: &[veloce_providers::Request]) -> bool {
    requests
        .iter()
        .flat_map(|r| &r.messages)
        .flat_map(|m| &m.content)
        .any(|p| matches!(p, ContentPart::Answer { content, .. } if content == "found"))
}

/// `lead` calls `x`, which asks `y` without waiting: `x` gets the answer
/// before its own turn ends, and the conversation never hears of it.
async fn nested(test: &str, call: (&'static str, Value), wanted: &[&str]) {
    let (f, tasks, conversation) = durable(test, "yolo");
    let (release, gate) = held();
    f.script.calls("lead", vec![call]);
    f.script.text("lead", "done");
    f.script.calls("x", vec![later("y", "a sub-question")]);
    f.script.text("x", "asked");
    f.script.text("x", "y said found");
    f.script.on("y", gate, Reply::Text("found"));
    let mut handle = Session::resume(f.team.clone(), &conversation)
        .unwrap()
        .spawn();
    send(&mut handle, message("go")).await;
    // `x` has nothing left to do but wait for `y`.
    wait_for(|| f.script.requests("x").len() == 2).await;
    if wanted.is_empty() {
        release.add_permits(1);
        finish(&mut handle).await;
    } else {
        // The turn of `lead` is over before `y` answers.
        finish(&mut handle).await;
        release.add_permits(1);
        wait_for(|| tasks.list(conversation.id).unwrap()[0].state == TaskState::Done).await;
    }
    settled(&mut handle).await;
    f.script.text("lead", "next done");
    send(&mut handle, message("next")).await;
    finish(&mut handle).await;

    assert!(answered(&f.script.requests("x")), "x has no answer of y");
    let lead = f.script.requests("lead");
    assert!(!answered(&lead), "the answer of y went to lead");
    assert!(format!("{lead:?}").contains("y said found"));
    let listed = tasks.list(conversation.id).unwrap();
    let targets: Vec<_> = listed.iter().map(|t| t.target.as_str()).collect();
    assert_eq!(targets, wanted);
}

#[tokio::test]
async fn the_answer_to_a_consulted_bot_comes_back_to_it() {
    nested("durable-nested", ask("x", "a question"), &[]).await;
}

#[tokio::test]
async fn the_answer_to_a_bot_of_a_durable_ticket_comes_back_to_it() {
    nested("durable-nested-later", later("x", "a question"), &["x"]).await;
}

/// The bot and its ticket ask at the same time: each request is answered.
#[tokio::test(start_paused = true)]
async fn the_request_of_a_ticket_does_not_hide_the_one_of_the_turn() {
    let (f, _tasks, conversation) = durable("durable-both-ask", "strict");
    let id = conversation.id;
    let home = f.folder.parent().unwrap().join("home");
    let spec = "name='lead'\nprovider='s'\nmodel='lead'\npolicy='strict'\ntools=['ask','write']\n";
    std::fs::write(home.join("bots/lead.toml"), spec).unwrap();
    let hub = Hub::new(f.team.clone());
    let (held, gate) = held();
    f.script.calls("lead", vec![later("x", "a question")]);
    f.script.calls("lead", vec![write("lead.txt", "mine")]);
    f.script.text("lead", "over");
    f.script
        .on("x", gate, Reply::Calls(vec![write("out.txt", "written")]));
    f.script.text("x", "all done");
    let mut window = hub.open(id).unwrap();
    hub.send(id, "go".into(), None).await.unwrap();
    let mut requests = Vec::new();
    while requests.len() < 2 {
        let event = tokio::time::timeout(Duration::from_secs(60), window.events.recv());
        if let Some((bots, call)) = asked(&event.await.expect("no request").unwrap()) {
            requests.push((bots, call));
            // The ticket asks once the bot waits.
            held.add_permits(1);
        }
    }
    assert!(requests[0].0.is_empty(), "{requests:?}");
    assert_eq!(requests[1].0, ["x"]);
    // The oldest is the one shown, and both can be answered.
    assert_eq!(pulse(&hub, id).permission.unwrap().call_id, requests[0].1);
    let tool = hub.pending_tool(id, &requests[0].1);
    assert_eq!(tool.as_deref(), Some("write"));
    for (_, call) in requests {
        assert!(hub.answer(id, call.clone(), true).await.unwrap(), "{call}");
    }
    wait_for(|| hub.conversation(id).unwrap().unread).await;
    wait_for(|| f.folder.join("lead.txt").exists()).await;
    wait_for(|| f.folder.join("out.txt").exists()).await;
}

/// The number of a deleted conversation serves again: what its tickets were
/// doing must not reach the new one.
#[tokio::test(start_paused = true)]
async fn the_tickets_of_a_deleted_conversation_go_with_it() {
    let (f, tasks, conversation) = durable("durable-deleted", "yolo");
    let id = conversation.id;
    let hub = Hub::new(f.team.clone());
    let ((held, gate), (first, over)) = (held(), held());
    f.script
        .calls("lead", vec![later("x", "kept"), later("y", "running")]);
    f.script.text("lead", "on it");
    f.script
        .on("x", over, Reply::Text("kept for the next turn"));
    f.script
        .on("y", gate, Reply::Calls(vec![write("out.txt", "written")]));
    f.script.text("y", "all done");
    hub.send(id, "go".into(), None).await.unwrap();
    wait_for(|| hub.conversation(id).unwrap().unread).await;
    // One is over, its answer kept for the next turn; the other still works.
    first.add_permits(1);
    wait_for(|| tasks.list(id).unwrap()[0].state == TaskState::Done).await;

    hub.delete_conversation(id).await.unwrap();
    let next = hub.create("lead", None).unwrap().id;
    assert_eq!(next, id);
    held.add_permits(1);
    tokio::time::sleep(Duration::from_secs(1)).await;
    f.script.text("lead", "hello");
    hub.send(next, "new".into(), None).await.unwrap();
    wait_for(|| hub.conversation(next).unwrap().unread).await;
    let last = f.script.requests("lead").pop().unwrap();
    assert!(!answered(&[last]), "an answer of the deleted conversation");
    assert!(!f.folder.join("out.txt").exists());
}

/// Stopped while it asks, a ticket leaves the place to the request of the turn.
#[tokio::test(start_paused = true)]
async fn the_request_of_a_stopped_ticket_no_longer_waits_during_the_turn() {
    let (f, tasks, conversation) = durable("durable-stopped-asking", "strict");
    let id = conversation.id;
    let home = f.folder.parent().unwrap().join("home");
    let spec = "name='lead'\nprovider='s'\nmodel='lead'\npolicy='strict'\ntools=['ask','write']\n";
    std::fs::write(home.join("bots/lead.toml"), spec).unwrap();
    let hub = Hub::new(f.team.clone());
    let (held, gate) = held();
    f.script.calls("lead", vec![later("x", "a question")]);
    f.script
        .on("lead", gate, Reply::Calls(vec![write("lead.txt", "mine")]));
    f.script.text("lead", "over");
    f.script.calls("x", vec![write("out.txt", "written")]);
    let mut window = hub.open(id).unwrap();
    hub.send(id, "go".into(), None).await.unwrap();
    let mut requests = Vec::new();
    while requests.len() < 2 {
        let event = tokio::time::timeout(Duration::from_secs(60), window.events.recv());
        if let Some((_, call)) = asked(&event.await.expect("no request").unwrap()) {
            requests.push(call);
            // The bot asks once its ticket waits.
            held.add_permits(1);
        }
    }
    assert_eq!(pulse(&hub, id).permission.unwrap().call_id, requests[0]);
    hub.stop_task(id, tasks.list(id).unwrap()[0].id).unwrap();
    assert_eq!(pulse(&hub, id).permission.unwrap().call_id, requests[1]);
    assert!(hub.answer(id, requests[1].clone(), true).await.unwrap());
    wait_for(|| f.folder.join("lead.txt").exists()).await;
    assert!(!f.folder.join("out.txt").exists());
}

/// The answers that a request gives, by ticket.
fn given(request: &veloce_providers::Request) -> Vec<(u32, String)> {
    let parts = request.messages.iter().flat_map(|m| &m.content);
    parts
        .filter_map(|p| match p {
            ContentPart::Answer {
                ticket, content, ..
            } => Some((*ticket, content.clone())),
            _ => None,
        })
        .collect()
}

/// The server starts again before the next turn: the answer is still given,
/// once, and not again after another restart.
#[tokio::test(start_paused = true)]
async fn an_answer_kept_for_the_next_turn_outlives_a_restart() {
    let (mut f, tasks, conversation) = durable("durable-next-server", "yolo");
    let (held, gate) = held();
    f.script.calls("lead", vec![later("x", "a question")]);
    f.script.text("lead", "on it");
    f.script.on("x", gate, Reply::Text("found"));
    let mut handle = Session::resume(f.team.clone(), &conversation)
        .unwrap()
        .spawn();
    send(&mut handle, message("go")).await;
    finish(&mut handle).await;
    held.add_permits(1);
    settled(&mut handle).await;
    drop((handle, tasks));
    // The time the session takes to let go of the conversation.
    tokio::time::sleep(Duration::from_secs(1)).await;

    for round in ["first", "second"] {
        f.team.tasks = Some(Arc::new(TaskStore::open(f.store.clone()).unwrap()));
        let mut handle = Session::resume(f.team.clone(), &conversation)
            .unwrap()
            .spawn();
        f.script.text("lead", "thanks");
        send(&mut handle, message(round)).await;
        finish(&mut handle).await;
        let last = f.script.requests("lead").pop().unwrap();
        // The second time, it is there as part of the history only.
        assert_eq!(given(&last), [(1, "found".to_owned())], "{round}");
        drop(handle);
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

/// A turn that fails leaves the answer it was given for the next one, a
/// restart between the two included.
#[tokio::test(start_paused = true)]
async fn an_answer_given_to_a_failed_turn_outlives_a_restart() {
    let (mut f, tasks, conversation) = durable("durable-next-server-failed", "yolo");
    let (held, gate) = held();
    f.script.calls("lead", vec![later("x", "a question")]);
    f.script.text("lead", "on it");
    f.script.on("x", gate, Reply::Text("found"));
    let mut handle = Session::resume(f.team.clone(), &conversation)
        .unwrap()
        .spawn();
    send(&mut handle, message("go")).await;
    finish(&mut handle).await;
    held.add_permits(1);
    settled(&mut handle).await;
    f.script.on("lead", Gate::Open, Reply::Fail);
    send(&mut handle, message("fails")).await;
    let events = finish(&mut handle).await;
    assert!(
        events.iter().any(|e| matches!(e, Event::Error { .. })),
        "{events:#?}"
    );
    drop((handle, tasks));
    // The time the session takes to let go of the conversation.
    tokio::time::sleep(Duration::from_secs(1)).await;

    f.team.tasks = Some(Arc::new(TaskStore::open(f.store.clone()).unwrap()));
    let mut handle = Session::resume(f.team.clone(), &conversation)
        .unwrap()
        .spawn();
    f.script.text("lead", "thanks");
    send(&mut handle, message("again")).await;
    finish(&mut handle).await;
    let last = f.script.requests("lead").pop().unwrap();
    assert_eq!(given(&last), [(1, "found".to_owned())]);
}
