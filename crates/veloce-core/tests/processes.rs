//! `shell` with `keep`, through the hub. The clock is real: the commands are.

mod script;

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use script::*;
use serde_json::{Value, json};
use tokio::sync::{Semaphore, broadcast};
use veloce_core::hub::Hub;
use veloce_proto::{ContentPart, Event, Message, ProcessState, Role};

fn keep_fixture(test: &str, policy: &str) -> Fixture {
    let f = fixture(&format!("keep-{test}"), policy);
    let home = f.folder.parent().unwrap().join("home");
    for name in ["lead", "x"] {
        let spec = format!(
            "name='{name}'\nprovider='s'\nmodel='{name}'\npolicy='{policy}'\n\
             tools=['ask','read','shell']\n"
        );
        std::fs::write(home.join(format!("bots/{name}.toml")), spec).unwrap();
    }
    f
}

fn keep(command: &str) -> (&'static str, Value) {
    ("shell", json!({"command": command, "keep": true}))
}

fn job(process: &str, stop: bool) -> (&'static str, Value) {
    ("job", json!({"process": process, "stop": stop}))
}

async fn ended(events: &mut broadcast::Receiver<Event>) {
    let all = async { while !events.recv().await.unwrap().ends_turn() {} };
    tokio::time::timeout(Duration::from_secs(30), all)
        .await
        .unwrap();
}

async fn appears(file: &Path) {
    for _ in 0..500 {
        if file.exists() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("never appeared");
}

/// What the model reads of the last message of the user.
fn said(messages: &[Message]) -> String {
    let last = messages.iter().rfind(|m| m.role == Role::User).unwrap();
    let texts = last.content.iter().filter_map(|p| match p {
        ContentPart::Text { text } => Some(text.as_str()),
        _ => None,
    });
    texts.collect::<Vec<_>>().join("\n")
}

#[tokio::test]
async fn a_kept_process_outlives_its_turn_and_stop_and_its_end_is_told() {
    let f = keep_fixture("outlives", "yolo");
    let line = "echo up; while [ ! -e die ]; do sleep 0.05; done; touch dead; exit 3";
    let held = Arc::new(Semaphore::new(0));
    f.script.calls("lead", vec![keep(line)]);
    f.script.text("lead", "started");
    f.script
        .on("lead", Gate::Held(held.clone()), Reply::Text("never"));
    f.script
        .calls("lead", vec![("read", json!({"path": "die"}))]);
    f.script.text("lead", "seen");
    let hub = Hub::new(f.team.clone());
    let processes = hub.processes().unwrap().clone();
    let id = hub
        .create("lead", Some(f.folder.to_str().unwrap()))
        .unwrap()
        .id;
    let mut window = hub.open(id).unwrap();

    hub.send(id, "go".into(), None).await.unwrap();
    ended(&mut window.events).await;
    let history = f.script.requests("lead").pop().unwrap();
    let started = &results(&history.messages)[0];
    assert!(
        started.0.starts_with("p1 started") && started.0.ends_with("up\n") && !started.1,
        "{started:?}"
    );
    assert_eq!(processes.get(1).unwrap().state, ProcessState::Running);

    // Stop ends the turn, not the process, which the next one is reminded of.
    hub.send(id, "again".into(), None).await.unwrap();
    while f.script.requests("lead").len() < 3 {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let reminded = said(&f.script.requests("lead")[2].messages);
    assert!(
        reminded.starts_with("again\n") && reminded.contains("p1 `"),
        "{reminded}"
    );
    hub.cancel(id).await.unwrap();
    ended(&mut window.events).await;
    assert_eq!(processes.get(1).unwrap().state, ProcessState::Running);

    // It dies while nobody works: nothing is woken, the next turn is told.
    std::fs::write(f.folder.join("die"), "").unwrap();
    appears(&f.folder.join("dead")).await;
    while processes.get(1).unwrap().state == ProcessState::Running {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(f.script.requests("lead").len(), 3);
    hub.send(id, "and".into(), None).await.unwrap();
    ended(&mut window.events).await;
    let requests = f.script.requests("lead");
    let told = said(&requests[3].messages);
    assert!(told.contains("exited with status 3"), "{told}");
    // Once, and it is not kept with the message.
    let again = results(&requests[4].messages);
    assert!(!again.last().unwrap().0.contains("[Veloce"), "{again:?}");
    let history = format!("{:?}", hub.open(id).unwrap().history);
    assert!(!history.contains("[Veloce"), "{history}");
    processes.shutdown().await;
}

#[tokio::test]
async fn an_end_during_a_turn_is_told_with_a_result_and_a_consulted_bot_sees_the_process() {
    let f = keep_fixture("during", "yolo");
    std::fs::write(f.folder.join("f"), "content").unwrap();
    let dying = "while [ ! -e die ]; do sleep 0.05; done; exit 4";
    let held = Arc::new(Semaphore::new(0));
    f.script.calls("lead", vec![keep(dying), keep("sleep 30")]);
    f.script.on(
        "lead",
        Gate::Held(held.clone()),
        Reply::Calls(vec![("read", json!({"path": "f"}))]),
    );
    f.script.calls("lead", vec![ask("x", "stop it")]);
    f.script.calls("x", vec![job("p2", true)]);
    let hub = Hub::new(f.team.clone());
    let processes = hub.processes().unwrap().clone();
    let id = hub
        .create("lead", Some(f.folder.to_str().unwrap()))
        .unwrap()
        .id;
    let mut window = hub.open(id).unwrap();
    hub.send(id, "go".into(), None).await.unwrap();
    while f.script.requests("lead").len() < 2 {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    std::fs::write(f.folder.join("die"), "").unwrap();
    while processes.get(1).unwrap().state == ProcessState::Running {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    held.add_permits(1);
    ended(&mut window.events).await;
    let history = f.script.requests("lead").pop().unwrap();
    let results = results(&history.messages);
    assert!(
        results[2].0.starts_with("content") && results[2].0.contains("exited with status 4"),
        "{results:?}"
    );
    let consulted = f.script.requests("x");
    assert!(said(&consulted[0].messages).contains("p2 `"));
    assert_eq!(processes.get(2).unwrap().state, ProcessState::Stopped);
}

#[tokio::test]
async fn keep_is_asked_apart_from_shell_and_refused_without_a_hub() {
    let f = keep_fixture("asked", "auto");
    let home = f.folder.parent().unwrap().join("home");
    let allow = "[[rules]]\ntool='shell'\npattern='*'\naction='allow'\n";
    std::fs::write(home.join("policy.toml"), allow).unwrap();
    f.script.calls("lead", vec![keep("sleep 30")]);
    f.script.calls("lead", vec![keep("sleep 30")]);
    let mut handle = f.session();
    send(&mut handle, message("go")).await;
    finish(&mut handle).await;
    let refused = results(&f.script.requests("lead")[1].messages);
    assert!(
        refused[0].1 && refused[0].0.contains("`keep` needs `veloce serve`"),
        "{refused:?}"
    );
    drop(handle);

    let f = keep_fixture("asked-hub", "auto");
    let home = f.folder.parent().unwrap().join("home");
    std::fs::write(home.join("policy.toml"), allow).unwrap();
    f.script.calls("lead", vec![keep("sleep 30")]);
    let hub = Hub::new(f.team.clone());
    let id = hub
        .create("lead", Some(f.folder.to_str().unwrap()))
        .unwrap()
        .id;
    let mut window = hub.open(id).unwrap();
    hub.send(id, "go".into(), None).await.unwrap();
    let (call_id, summary) = loop {
        let event = window.events.recv().await.unwrap();
        if let Event::PermissionAsked {
            call_id, summary, ..
        } = event
        {
            break (call_id, summary);
        }
    };
    assert_eq!(summary, "shell sleep 30 (keeps running after this turn)");
    assert!(hub.processes().unwrap().list().is_empty());
    hub.answer(id, call_id, true).await.unwrap();
    ended(&mut window.events).await;
    assert_eq!(hub.processes().unwrap().list().len(), 1);
    // Deleting the conversation stops and forgets them.
    hub.delete_conversation(id).await.unwrap();
    assert!(hub.processes().unwrap().list().is_empty());
}
