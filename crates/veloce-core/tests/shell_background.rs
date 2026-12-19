//! `shell` with `wait: false`, and `job`. The clock is real: the commands are.

mod script;

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use script::*;
use serde_json::{Value, json};
use tokio::sync::Semaphore;
use veloce_core::hub::Hub;
use veloce_proto::{Command, ContentPart, Event, Message};

fn shell_fixture(test: &str, policy: &str) -> Fixture {
    let f = fixture(&format!("shell-{test}"), policy);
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

fn behind(command: &str) -> (&'static str, Value) {
    ("shell", json!({"command": command, "wait": false}))
}

fn job(ticket: u32, stop: bool) -> (&'static str, Value) {
    ("job", json!({"ticket": ticket, "stop": stop}))
}

fn held() -> (Arc<Semaphore>, Gate) {
    let held = Arc::new(Semaphore::new(0));
    (held.clone(), Gate::Held(held))
}

/// `(ticket, command, content, is error)` of the late results in a history.
fn late(messages: &[Message]) -> Vec<(u32, String, String, bool)> {
    let parts = messages.iter().flat_map(|m| &m.content);
    let mut late: Vec<_> = parts
        .filter_map(|p| match p {
            ContentPart::Answer {
                ticket,
                command,
                content,
                is_error,
                ..
            } => Some((*ticket, command.clone()?, content.clone(), *is_error)),
            _ => None,
        })
        .collect();
    late.sort();
    late
}

fn done(ticket: u32, command: &str, content: &str, is_error: bool) -> (u32, String, String, bool) {
    (ticket, command.into(), content.into(), is_error)
}

/// The process is gone, or only waits to be reaped by whoever inherited it.
async fn gone(pid_file: &Path) -> bool {
    let pid = std::fs::read_to_string(pid_file).unwrap();
    let status = format!("/proc/{}/status", pid.trim());
    for _ in 0..100 {
        match std::fs::read_to_string(&status) {
            Ok(status) if !status.contains("State:\tZ") => {}
            _ => return true,
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    false
}

async fn started(file: &Path) {
    for _ in 0..500 {
        if std::fs::read_to_string(file).is_ok_and(|s| s.ends_with('\n')) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("never started");
}

#[tokio::test]
async fn commands_run_together_and_their_output_comes_later() {
    let f = shell_fixture("together", "yolo");
    std::fs::write(f.folder.join("f"), "content").unwrap();
    // Each waits for the other: they can only end if both run.
    let one = "touch a; while [ ! -e b ]; do sleep 0.01; done; echo one";
    let two = "touch b; while [ ! -e a ]; do sleep 0.01; done; echo two; exit 3";
    let slow = "echo early; sleep 30";
    let timed = (
        "shell",
        json!({"command": slow, "wait": false, "timeout": 1}),
    );
    f.script
        .calls("lead", vec![behind(one), behind(two), timed, read("f")]);
    let mut handle = f.session();
    send(&mut handle, message("go")).await;
    let events = finish(&mut handle).await;
    assert!(matches!(events.last(), Some(Event::MessageEnd { .. })));
    let first = &f.script.requests("lead")[1];
    let tickets = results(&first.messages);
    assert_eq!(tickets.len(), 4);
    for (n, (content, is_error)) in tickets.iter().take(3).enumerate() {
        let expected = format!("#{} started in the background", n + 1);
        assert!(content.starts_with(&expected) && !is_error, "{content}");
    }
    assert!(tickets[3].0.contains("content"));
    let history = f.script.requests("lead").pop().unwrap();
    assert_eq!(
        late(&history.messages),
        [
            done(1, one, "one\n", false),
            done(2, two, "exit status: 3\ntwo\n", true),
            done(3, slow, "timeout after 1 s\nearly\n", true),
        ]
    );
}

#[tokio::test]
async fn job_reads_and_stops_the_commands_of_its_bot_only() {
    let f = shell_fixture("job", "yolo");
    let (step, gate) = held();
    let line = "echo working; sleep 30";
    f.script.calls("lead", vec![behind(line)]);
    f.script.on("lead", gate, Reply::Calls(vec![job(1, false)]));
    f.script.calls("lead", vec![ask("x", "look")]);
    f.script.calls("x", vec![job(1, true)]);
    f.script.text("x", "nothing");
    f.script.calls("lead", vec![job(2, false)]);
    f.script.calls("lead", vec![job(1, true)]);
    let mut handle = f.session();
    send(&mut handle, message("go")).await;
    settled(&mut handle).await;
    step.add_permits(1);
    finish(&mut handle).await;

    let refused = results(&f.script.requests("x")[1].messages);
    assert!(refused[0].1, "{refused:?}");
    assert!(refused[0].0.contains("no background command #1"));
    let history = f.script.requests("lead").pop().unwrap();
    let results = results(&history.messages);
    assert!(
        results[1].0.starts_with("#1 running for ") && results[1].0.ends_with("working\n"),
        "{results:?}"
    );
    assert!(results[3].1 && results[3].0.contains("no background command #2"));
    assert!(results[4].0.contains("being stopped"), "{results:?}");
    let late = late(&history.messages);
    assert!(
        late[0].2.starts_with("stopped after ") && late[0].2.ends_with("working\n"),
        "{late:?}"
    );
}

#[tokio::test]
async fn stop_kills_the_whole_group_and_keeps_the_output() {
    let f = shell_fixture("cancel", "yolo");
    let line = "echo begun; sleep 30 & echo $! > pid; wait";
    let (_never, gate) = held();
    f.script.calls("lead", vec![behind(line)]);
    f.script.on("lead", gate, Reply::Text("never"));
    let hub = Hub::new(f.team.clone());
    let id = hub
        .create("lead", Some(f.folder.to_str().unwrap()))
        .unwrap()
        .id;
    let mut window = hub.open(id).unwrap();
    hub.send(id, "go".into(), None).await.unwrap();
    started(&f.folder.join("pid")).await;
    let arriving = hub.open(id).unwrap().replay;
    assert!(
        arriving
            .iter()
            .any(|e| matches!(e, Event::AskSent { command: Some(command), .. } if command == line)),
        "{arriving:#?}"
    );
    // The pid file can be there before "begun" is read from the pipe: let the
    // reader catch up, or the kept output is sometimes empty.
    tokio::time::sleep(Duration::from_millis(300)).await;
    hub.cancel(id).await.unwrap();
    while !window.events.recv().await.unwrap().ends_turn() {}
    assert!(gone(&f.folder.join("pid")).await);
    let late = late(&hub.open(id).unwrap().history);
    assert!(late[0].3, "{late:?}");
    assert!(
        late[0].2.starts_with("stopped before its end") && late[0].2.ends_with("begun\n"),
        "{late:?}"
    );
}

#[tokio::test]
async fn a_refused_command_gets_no_ticket_and_the_limit_is_the_configured_one() {
    let f = shell_fixture("refused", "auto");
    let home = f.folder.parent().unwrap().join("home");
    let config = std::fs::read_to_string(home.join("config.toml")).unwrap();
    std::fs::write(
        home.join("config.toml"),
        format!("{config}[shell]\nmax_timeout=7\n"),
    )
    .unwrap();
    let timed = (
        "shell",
        json!({"command": "touch made", "wait": false, "timeout": 100}),
    );
    f.script.calls("lead", vec![timed.clone()]);
    f.script.calls("lead", vec![timed]);
    let mut handle = f.session();
    send(&mut handle, message("go")).await;
    let events = until(&mut handle, |e| asked(e).is_some()).await;
    let Some(Event::PermissionAsked {
        call_id, summary, ..
    }) = events.last()
    else {
        panic!("{events:#?}");
    };
    assert_eq!(
        summary,
        "shell touch made (in the background, stopped after 7 s)"
    );
    send(&mut handle, answer(call_id, false)).await;
    let events = until(&mut handle, |e| asked(e).is_some()).await;
    assert!(!events.iter().any(|e| matches!(e, Event::AskSent { .. })));
    assert!(!f.folder.join("made").exists());
    let (_, second) = asked(events.last().unwrap()).unwrap();
    send(
        &mut handle,
        Command::Permission {
            call_id: second,
            allow: true,
        },
    )
    .await;
    finish(&mut handle).await;
    let history = f.script.requests("lead").pop().unwrap();
    let results = results(&history.messages);
    assert_eq!(
        results[0],
        ("refused by the user".to_owned(), true),
        "{results:?}"
    );
    assert!(
        results[1]
            .0
            .ends_with("[timeout lowered to 7 s, the longest allowed]"),
        "{results:?}"
    );
    assert!(f.folder.join("made").exists());
}
