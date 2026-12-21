//! The summary of what each open conversation does (`Pulse`): what the hub
//! keeps from the events, and how often it tells.

mod script;

use std::sync::Arc;
use std::time::Duration;

use script::*;
use serde_json::{Value, json};
use tokio::sync::{Semaphore, broadcast};
use veloce_core::hub::Hub;
use veloce_proto::{ConversationState, Pulse, ToolStatus};

fn lead(f: &Fixture) {
    let spec = "name='lead'\nprovider='s'\nmodel='lead'\npolicy='yolo'\n\
                tools=['ask','read','write']\n";
    std::fs::write(f.team.global.join("bots/lead.toml"), spec).unwrap();
}

fn series() -> Value {
    json!({"questions": [
        {"title": "Which format?", "kind": "single", "options": ["CSV", "JSON"]},
        {"title": "Overwrite?", "kind": "confirm"},
    ]})
}

/// Lets everything happen, then gives the pulses sent.
async fn told(pulses: &mut broadcast::Receiver<Pulse>) -> Vec<Pulse> {
    tokio::time::sleep(Duration::from_secs(1)).await;
    std::iter::from_fn(|| pulses.try_recv().ok()).collect()
}

fn only(hub: &Hub) -> Pulse {
    let mut all = hub.pulses();
    assert_eq!(all.len(), 1, "{all:?}");
    all.remove(0)
}

#[tokio::test(start_paused = true)]
async fn a_tool_is_running_then_ok_or_in_error_and_stays_after_the_turn() {
    let f = fixture("pulse-tool", "yolo");
    let hub = Hub::new(f.team.clone());
    let id = hub.create("lead", None).unwrap().id;
    let gate = Arc::new(Semaphore::new(0));

    // Held after its call: the result is in, the model has not answered.
    f.script.calls("lead", vec![write("a.txt", "a")]);
    f.script
        .on("lead", Gate::Held(gate.clone()), Reply::Text("done"));
    hub.send(id, "go".into(), None).await.unwrap();
    tokio::time::sleep(Duration::from_secs(1)).await;
    let pulse = only(&hub);
    assert_eq!(pulse.state, ConversationState::Running);
    assert!(pulse.turn_started_at.is_some());
    let tool = pulse.last_tool.unwrap();
    assert_eq!((tool.name.as_str(), tool.status), ("write", ToolStatus::Ok));
    assert!(tool.summary.contains("a.txt"), "{}", tool.summary);

    gate.add_permits(1);
    tokio::time::sleep(Duration::from_secs(1)).await;
    let pulse = only(&hub);
    assert_eq!(pulse.state, ConversationState::Idle);
    assert_eq!(pulse.turn_started_at, None);
    assert_eq!(pulse.last_tool.unwrap().status, ToolStatus::Ok);

    // A call that fails.
    f.script.calls("lead", vec![read("missing.txt")]);
    hub.send(id, "again".into(), None).await.unwrap();
    tokio::time::sleep(Duration::from_secs(1)).await;
    let tool = only(&hub).last_tool.unwrap();
    assert_eq!(
        (tool.name.as_str(), tool.status),
        ("read", ToolStatus::Error)
    );
}

#[tokio::test(start_paused = true)]
async fn a_long_argument_is_cut() {
    let f = fixture("pulse-cut", "yolo");
    let hub = Hub::new(f.team.clone());
    let id = hub.create("lead", None).unwrap().id;
    f.script
        .calls("lead", vec![write("a.txt", &"x".repeat(5000))]);
    hub.send(id, "go".into(), None).await.unwrap();
    tokio::time::sleep(Duration::from_secs(1)).await;
    let summary = only(&hub).last_tool.unwrap().summary;
    assert_eq!(summary.chars().count(), 201, "{summary}");
    assert!(summary.ends_with('…'));
}

#[tokio::test(start_paused = true)]
async fn a_consulted_bot_shows_with_its_last_tool_until_it_answers() {
    let f = fixture("pulse-ask", "yolo");
    let hub = Hub::new(f.team.clone());
    let id = hub.create("lead", None).unwrap().id;
    let gate = Arc::new(Semaphore::new(0));
    f.script.calls("lead", vec![ask("x", "do it")]);
    f.script.calls("x", vec![write("b.txt", "b")]);
    f.script
        .on("x", Gate::Held(gate.clone()), Reply::Text("ok"));
    hub.send(id, "go".into(), None).await.unwrap();
    tokio::time::sleep(Duration::from_secs(1)).await;

    let pulse = only(&hub);
    assert_eq!(pulse.calls.len(), 1, "{pulse:?}");
    let call = &pulse.calls[0];
    assert_eq!((call.bot.as_str(), call.background), ("x", false));
    assert!(call.call_id.is_some());
    let tool = call.last_tool.as_ref().unwrap();
    assert_eq!((tool.name.as_str(), tool.status), ("write", ToolStatus::Ok));
    // The tool of the bot of the conversation is the `ask`.
    assert_eq!(pulse.last_tool.unwrap().name, "ask");

    gate.add_permits(1);
    tokio::time::sleep(Duration::from_secs(1)).await;
    let pulse = only(&hub);
    assert!(pulse.calls.is_empty());
    let tool = pulse.last_tool.unwrap();
    assert_eq!((tool.name.as_str(), tool.status), ("ask", ToolStatus::Ok));
}

#[tokio::test(start_paused = true)]
async fn a_permission_waits_in_the_pulse_until_it_is_answered() {
    let f = fixture("pulse-permission", "strict");
    let hub = Hub::new(f.team.clone());
    let id = hub.create("lead", None).unwrap().id;
    let mut pulses = hub.watch_pulses();
    f.script.calls("lead", vec![write("a.txt", "a")]);
    hub.send(id, "go".into(), None).await.unwrap();

    let sent = told(&mut pulses).await;
    let last = sent.last().unwrap();
    assert_eq!(last.state, ConversationState::Permission);
    let asked = last.permission.clone().expect("a permission is asked");
    assert!(asked.expires_at.is_some());
    assert_eq!(only(&hub).permission, Some(asked.clone()));
    // Running first, as the turn began: nothing is lost by the grouping.
    assert_eq!(sent[0].state, ConversationState::Running);

    assert!(hub.answer(id, asked.call_id, true).await.unwrap());
    let sent = told(&mut pulses).await;
    let last = sent.last().unwrap();
    assert_eq!(last.permission, None);
    assert_eq!(last.state, ConversationState::Idle);
}

#[tokio::test(start_paused = true)]
async fn questions_are_counted_once_the_turn_is_over() {
    let f = fixture("pulse-questions", "yolo");
    lead(&f);
    let hub = Hub::new(f.team.clone());
    let id = hub.create("lead", None).unwrap().id;
    let mut pulses = hub.watch_pulses();
    f.script.calls("lead", vec![("ask_user", series())]);
    hub.send(id, "go".into(), None).await.unwrap();
    let sent = told(&mut pulses).await;
    let last = sent.last().unwrap();
    assert_eq!(last.state, ConversationState::Idle);
    assert!(last.awaiting_answer);
    assert_eq!(last.questions, 2);
    assert_eq!(last.last_tool.as_ref().unwrap().name, "ask_user");

    // A message of the human leaves them.
    hub.send(id, "forget it".into(), None).await.unwrap();
    let sent = told(&mut pulses).await;
    let last = sent.last().unwrap();
    assert!(!last.awaiting_answer);
    assert_eq!(last.questions, 0);
}

#[tokio::test(start_paused = true)]
async fn the_changes_are_grouped_but_the_last_one_always_comes() {
    let f = fixture("pulse-grouped", "yolo");
    let hub = Hub::new(f.team.clone());
    let id = hub.create("lead", None).unwrap().id;
    let mut pulses = hub.watch_pulses();
    let gate = Arc::new(Semaphore::new(0));
    // Three calls, each a change of the last tool, then the turn stays open.
    f.script.calls(
        "lead",
        vec![read("a"), write("b", "b"), write("c", "c"), read("d")],
    );
    f.script
        .on("lead", Gate::Held(gate.clone()), Reply::Text("done"));
    hub.send(id, "go".into(), None).await.unwrap();

    let sent = told(&mut pulses).await;
    // The turn begins (at once), then every change of the first half second
    // is told in one.
    assert_eq!(sent.len(), 2, "{sent:?}");
    assert_eq!(sent[0].state, ConversationState::Running);
    assert_eq!(sent.last(), Some(&only(&hub)));
    let tool = sent[1].last_tool.as_ref().unwrap();
    assert_eq!(
        (tool.name.as_str(), tool.status),
        ("read", ToolStatus::Error)
    );

    // The end of the turn does not wait for the delay.
    gate.add_permits(1);
    tokio::task::yield_now().await;
    let mut ended = None;
    for _ in 0..200 {
        tokio::time::sleep(Duration::from_millis(1)).await;
        ended = std::iter::from_fn(|| pulses.try_recv().ok())
            .find(|p| p.state == ConversationState::Idle);
        if ended.is_some() {
            break;
        }
    }
    assert!(ended.is_some());
}

#[tokio::test(start_paused = true)]
async fn a_closed_conversation_ends_idle_for_the_listeners() {
    let f = fixture("pulse-closed", "strict");
    let hub = Hub::new(f.team.clone());
    let id = hub.create("lead", None).unwrap().id;
    let mut pulses = hub.watch_pulses();
    f.script.calls("lead", vec![write("a.txt", "a")]);
    hub.send(id, "go".into(), None).await.unwrap();
    told(&mut pulses).await;
    assert_eq!(only(&hub).state, ConversationState::Permission);

    hub.delete_conversation(id).await.unwrap();
    let sent = told(&mut pulses).await;
    let last = sent.last().expect("told of the end");
    assert_eq!(last.state, ConversationState::Idle);
    assert_eq!(last.permission, None);
    assert!(hub.pulses().is_empty());
}
