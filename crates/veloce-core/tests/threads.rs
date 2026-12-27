//! Several conversations of one bot with another: each `thread` of an `ask` has
//! its own memory and its own order, within a turn and from one to the next.

mod script;

use std::sync::Arc;

use script::*;
use serde_json::{Value, json};
use tokio::sync::{Barrier, Semaphore};
use veloce_core::hub::Hub;
use veloce_core::{Handle, Session, TaskStore};
use veloce_proto::{Conversation, Message, TaskState};

fn threaded(bot: &str, thread: &str, question: &str, wait: bool) -> (&'static str, Value) {
    (
        "ask",
        json!({"bot": bot, "thread": thread, "question": question, "wait": wait}),
    )
}

/// What `bot` was sent at each request: the text of the messages.
fn seen(f: &Fixture, bot: &str) -> Vec<Vec<String>> {
    let requests = f.script.requests(bot);
    (requests.iter())
        .map(|r| r.messages.iter().map(Message::plain_text).collect())
        .collect()
}

/// As under a server, where the tickets outlive the turn.
fn durable(test: &str) -> (Fixture, Arc<TaskStore>, Conversation, Handle) {
    let mut f = fixture(test, "yolo");
    let tasks = Arc::new(TaskStore::open(f.store.clone()).unwrap());
    f.team.tasks = Some(tasks.clone());
    let conversation = f.team.conversation("lead", true).unwrap();
    let handle = resumed(&f, &conversation);
    (f, tasks, conversation, handle)
}

fn resumed(f: &Fixture, conversation: &Conversation) -> Handle {
    Session::resume(f.team.clone(), conversation)
        .unwrap()
        .spawn()
}

async fn turn(f: &Fixture, handle: &mut Handle, calls: Vec<(&'static str, Value)>) {
    f.script.calls("lead", calls);
    f.script.text("lead", "over");
    send(handle, message("go")).await;
    finish(handle).await;
}

#[tokio::test(start_paused = true)]
async fn fifteen_threads_of_one_bot_work_at_once_each_with_its_own_memory() {
    let (f, _, conversation, mut handle) = durable("threads-many");
    // None answers before all were asked.
    let barrier = Arc::new(Barrier::new(15));
    for _ in 0..15 {
        f.script
            .on("x", Gate::Met(barrier.clone()), Reply::Text("noted"));
    }
    let calls = (0..15).map(|i| threaded("x", &format!("t{i}"), &format!("q{i}"), true));
    turn(&f, &mut handle, calls.collect()).await;
    let first = seen(&f, "x");
    assert_eq!(first.len(), 15);
    assert!(
        first.iter().all(|messages| messages.len() == 1),
        "{first:?}"
    );

    // At another turn, a thread goes on, and the usual conversation is apart.
    f.script.text("x", "again");
    turn(&f, &mut handle, vec![threaded("x", "t7", "more", true)]).await;
    assert_eq!(seen(&f, "x")[15], ["lead: q7", "noted", "lead: more"]);
    f.script.text("x", "usual");
    turn(&f, &mut handle, vec![ask("x", "plain")]).await;
    assert_eq!(seen(&f, "x")[16], ["lead: plain"]);

    // So it does once the conversation is opened again.
    drop(handle);
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    let mut handle = resumed(&f, &conversation);
    f.script.text("x", "still");
    turn(&f, &mut handle, vec![threaded("x", "t7", "last", true)]).await;
    assert_eq!(seen(&f, "x")[17].len(), 5);
}

#[tokio::test(start_paused = true)]
async fn one_thread_answers_in_order_while_the_others_go_on() {
    let f = fixture("threads-order", "yolo");
    let held = Arc::new(Semaphore::new(0));
    f.script.calls(
        "lead",
        vec![
            threaded("x", "a", "first", true),
            threaded("x", "a", "second", true),
            threaded("x", "b", "beside", true),
        ],
    );
    for _ in 0..3 {
        f.script
            .on("x", Gate::Held(held.clone()), Reply::Text("ok"));
    }
    let mut handle = f.session();
    send(&mut handle, message("go")).await;
    settled(&mut handle).await;
    let mut now = seen(&f, "x").concat();
    now.sort();
    assert_eq!(now, ["lead: beside", "lead: first"]);
    held.add_permits(3);
    finish(&mut handle).await;
    assert_eq!(seen(&f, "x")[2], ["lead: first", "ok", "lead: second"]);
}

#[tokio::test(start_paused = true)]
async fn a_call_waits_for_the_ticket_an_earlier_turn_left_in_its_conversation() {
    for thread in ["", "login"] {
        let (f, tasks, conversation, mut handle) = durable(&format!("threads-turns-{thread}"));
        let held = Arc::new(Semaphore::new(0));
        f.script
            .on("x", Gate::Held(held.clone()), Reply::Text("one"));
        turn(&f, &mut handle, vec![threaded("x", thread, "first", false)]).await;
        turn(
            &f,
            &mut handle,
            vec![threaded("x", thread, "second", false)],
        )
        .await;
        settled(&mut handle).await;
        assert_eq!(seen(&f, "x").len(), 1);
        f.script.text("x", "two");
        held.add_permits(1);
        settled(&mut handle).await;
        // It remembers what the earlier ticket was about.
        assert_eq!(seen(&f, "x")[1], ["lead: first", "one", "lead: second"]);
        let listed = tasks.list(conversation.id).unwrap();
        assert!(
            listed
                .iter()
                .all(|t| t.state == TaskState::Done && t.target == "x")
        );
        let named = (!thread.is_empty()).then_some(thread);
        assert!(listed.iter().all(|t| t.thread.as_deref() == named));
    }
}

#[tokio::test(start_paused = true)]
async fn a_stopped_ticket_leaves_its_place_and_a_restart_keeps_the_thread() {
    let (f, tasks, conversation, mut handle) = durable("threads-stop");
    f.script.text("x", "noted");
    turn(&f, &mut handle, vec![threaded("x", "a", "remember", true)]).await;
    let never = Arc::new(Semaphore::new(0));
    f.script.on("x", Gate::Held(never), Reply::Text("never"));
    f.script.text("x", "after");
    turn(
        &f,
        &mut handle,
        vec![
            threaded("x", "a", "stuck", false),
            threaded("x", "a", "next", false),
        ],
    )
    .await;
    settled(&mut handle).await;
    assert_eq!(seen(&f, "x").len(), 2);
    let hub = Hub::new(f.team.clone());
    let stuck = tasks.list(conversation.id).unwrap()[0].id;
    hub.stop_task(conversation.id, stuck).unwrap();
    settled(&mut handle).await;
    let next = seen(&f, "x").pop().unwrap();
    assert_eq!(next[0], "lead: remember");
    assert_eq!(next.last().unwrap(), "lead: next");

    f.script.text("x", "replayed");
    let new = hub.restart_task(conversation.id, stuck).await.unwrap();
    assert_eq!(
        (new.target.as_str(), new.thread.as_deref()),
        ("x", Some("a"))
    );
    settled(&mut handle).await;
    let replayed = seen(&f, "x").pop().unwrap();
    assert_eq!(replayed[0], "lead: remember");
    assert!(replayed.last().unwrap().ends_with("stuck"), "{replayed:?}");
}

#[tokio::test(start_paused = true)]
async fn a_bot_asked_again_further_down_does_not_wait_for_itself() {
    let (f, _, _, mut handle) = durable("threads-cycle");
    f.script
        .calls("x", vec![threaded("y", "a", "deeper", true)]);
    f.script.calls("y", vec![threaded("x", "a", "back", true)]);
    f.script.text("x", "bottom");
    f.script.text("y", "middle");
    f.script.text("x", "top");
    turn(&f, &mut handle, vec![threaded("x", "a", "start", true)]).await;
    let last = f.script.requests("lead").pop().unwrap();
    assert_eq!(results(&last.messages), [ok("top")]);
    assert_eq!(seen(&f, "x")[1], ["y: back"]);
}

#[tokio::test(start_paused = true)]
async fn a_thread_that_is_no_plain_name_is_refused() {
    let f = fixture("threads-name", "yolo");
    let long = "a".repeat(41);
    let names = ["a/b", "a~b", "a b", "é", long.as_str()];
    let calls = names.map(|name| threaded("x", name, "q", true));
    f.script.calls("lead", calls.to_vec());
    let mut handle = f.session();
    send(&mut handle, message("go")).await;
    finish(&mut handle).await;
    let last = f.script.requests("lead").pop().unwrap();
    let results = results(&last.messages);
    assert_eq!(results.len(), names.len());
    assert!(
        (results.iter()).all(|(text, error)| *error && text.contains("`thread`")),
        "{results:?}"
    );
    assert!(f.script.requests("x").is_empty());
}
