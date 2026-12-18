//! Plan mode, the lock: the tools offered, the refusal of every call that
//! changes something (before any rule, in `yolo` too), the bots called on and
//! the copies, the line for the model, and the change of the mode during a turn.

mod script;

use std::time::Duration;

use script::*;
use serde_json::json;
use veloce_core::hub::Hub;
use veloce_core::{Handle, MemoryStore, Session};
use veloce_proto::{ContentPart, Event, Message, Role};
use veloce_providers::Request;

const REFUSED: &str =
    "Refused: plan mode is on, nothing can be changed. Put it in the plan instead.";
const NOTE: &str = "Plan mode is on:";

/// What a bot may be offered in plan mode.
const OFFERED: &[&str] = &[
    "read",
    "glob",
    "grep",
    "http_fetch",
    "doc_read",
    "skill_load",
    "memory_search",
    "recall",
    "show_image",
    "shell",
    "job",
    "ask",
    "subagent",
    // For the bot of the conversation only, checked in `plan_state.rs`.
    "present_plan",
];

const ALL: &[&str] = &[
    "ask", "subagent", "read", "write", "edit", "shell", "memory", "skills",
];

/// `lead` has these tools, and may create bots; `rules` is its `policy.toml`.
fn tools(f: &Fixture, policy: &str, names: &[&str]) {
    let spec = format!(
        "name='lead'\nprovider='s'\nmodel='lead'\npolicy='{policy}'\ntools={}\n\
         can_create_bots=true\n",
        json!(names)
    );
    std::fs::write(f.team.global.join("bots/lead.toml"), spec).unwrap();
}

fn allow_everything(f: &Fixture) {
    let rules: String = [
        "write",
        "edit",
        "shell",
        "keep",
        "memory_save",
        "skill_write",
        "bot_create",
    ]
    .iter()
    .map(|t| format!("[[rules]]\ntool='{t}'\npattern='*'\naction='allow'\n"))
    .collect();
    std::fs::write(f.team.global.join("policy.toml"), rules).unwrap();
}

/// A session of `lead` whose conversation is in plan mode.
fn planned(f: &Fixture) -> Handle {
    let conversation = f.team.conversation("lead", true).unwrap();
    f.store.set_plan(conversation.id, true).unwrap();
    let conversation = f.store.conversation(conversation.id).unwrap().unwrap();
    assert!(conversation.plan);
    Session::resume(f.team.clone(), &conversation)
        .unwrap()
        .spawn()
}

fn names(request: &Request) -> Vec<&str> {
    let mut names: Vec<&str> = request.tools.iter().map(|t| t.name.as_str()).collect();
    names.sort_unstable();
    names
}

fn texts(message: &Message) -> Vec<&str> {
    message
        .content
        .iter()
        .filter_map(|p| match p {
            ContentPart::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

fn says_plan(request: &Request) -> bool {
    request
        .messages
        .iter()
        .any(|m| m.role == Role::User && texts(m).iter().any(|t| t.starts_with(NOTE)))
}

fn refused(n: usize) -> Vec<(String, bool)> {
    vec![(REFUSED.into(), true); n]
}

#[tokio::test(start_paused = true)]
async fn nothing_that_changes_is_done_even_in_yolo_and_with_allow_rules() {
    let f = fixture("plan-yolo", "yolo");
    tools(&f, "yolo", ALL);
    allow_everything(&f);
    // To forget: the memory must exist for the call to get as far as the lock.
    let memory = f.store.put("me", "keep me", false).unwrap();
    f.script.calls(
        "lead",
        vec![
            write("a", "x"),
            ("edit", json!({"path": "a", "old": "x", "new": "y"})),
            ("shell", json!({"command": "touch b"})),
            ("shell", json!({"command": "ls > f"})),
            ("shell", json!({"command": "cat x | sh"})),
            ("shell", json!({"command": "sleep 1", "keep": true})),
            ("shell", json!({"command": "sleep 1", "wait": false})),
            ("memory_save", json!({"text": "kept", "scope": "me"})),
            ("memory_forget", json!({"id": memory})),
            (
                "skill_write",
                json!({"name": "s", "description": "d", "content": "c"}),
            ),
            ("bot_create", json!({"name": "z", "persona": "p"})),
        ],
    );
    let mut handle = planned(&f);
    send(&mut handle, message("go")).await;
    finish(&mut handle).await;

    let request = f.script.requests("lead").pop().unwrap();
    let results = results(&request.messages);
    for (content, error) in &results {
        assert!(error, "{content}");
    }
    // Each call of the list is refused with the words of the spec, or is a
    // tool this bot has not got at all: none ran.
    let words: Vec<&str> = results.iter().map(|r| r.0.as_str()).collect();
    assert_eq!(words, vec![REFUSED; 11], "{words:?}");
    // The memory is still there.
    assert!(f.store.get(memory).unwrap().is_some());
    for file in ["a", "b", "f"] {
        assert!(!f.folder.join(file).exists(), "{file}");
    }
}

// Real time: the commands run for real.
#[tokio::test]
async fn the_commands_that_only_read_go_on() {
    let f = fixture("plan-read", "yolo");
    tools(&f, "yolo", ALL);
    std::fs::write(f.folder.join("notes.txt"), "hello plan").unwrap();
    f.script.calls(
        "lead",
        vec![
            ("shell", json!({"command": "ls"})),
            ("shell", json!({"command": "cat notes.txt"})),
            ("shell", json!({"command": "git status"})),
            read("notes.txt"),
        ],
    );
    let mut handle = planned(&f);
    send(&mut handle, message("look")).await;
    finish(&mut handle).await;
    let request = f.script.requests("lead").pop().unwrap();
    let results = results(&request.messages);
    assert_eq!(results.len(), 4);
    assert_eq!(results[3], ok("hello plan"), "{results:?}");
    assert!(
        results[0].0.contains("notes.txt") && !results[0].1,
        "{results:?}"
    );
    assert!(results[1].0.contains("hello plan") && !results[1].1);
    // `git status` is read only; that it fails here (no repository) is not the lock.
    assert_ne!(results[2].0, REFUSED);
}

#[tokio::test(start_paused = true)]
async fn the_tools_offered_are_the_list_and_the_line_comes_with_the_message_only() {
    let f = fixture("plan-tools", "yolo");
    tools(&f, "yolo", ALL);
    f.script.text("lead", "outside plan");
    let mut handle = f.session();
    send(&mut handle, message("first")).await;
    finish(&mut handle).await;
    let normal = f.script.requests("lead").pop().unwrap();
    assert!(names(&normal).contains(&"write") && names(&normal).contains(&"memory_save"));
    assert!(!says_plan(&normal));

    let f = fixture("plan-tools-on", "yolo");
    tools(&f, "yolo", ALL);
    f.script.text("lead", "an answer");
    let mut handle = planned(&f);
    send(&mut handle, message("explore")).await;
    finish(&mut handle).await;
    let request = f.script.requests("lead").pop().unwrap();
    let offered = names(&request);
    for name in &offered {
        assert!(OFFERED.contains(name), "{name} offered in plan mode");
    }
    for name in [
        "read",
        "shell",
        "job",
        "ask",
        "subagent",
        "memory_search",
        "skill_load",
    ] {
        assert!(offered.contains(&name), "{name} missing: {offered:?}");
    }
    for name in [
        "write",
        "edit",
        "memory_save",
        "memory_forget",
        "skill_write",
        "bot_create",
        "plan_done",
    ] {
        assert!(!offered.contains(&name), "{name}");
    }
    assert!(offered.contains(&"present_plan"));
    // The line is on the message of the human, and the system prompt is the
    // one of any other conversation.
    assert!(says_plan(&request));
    assert!(!request.system.contains("Plan mode") && !normal.system.contains("Plan mode"));
    // What is sent is not what is kept.
    let kept = f.store.load("chat#1").unwrap().1;
    assert!(!kept.is_empty());
    for (_, message) in &kept {
        assert!(
            texts(message).iter().all(|t| !t.starts_with(NOTE)),
            "{message:?}"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_bot_called_on_by_ask_is_in_plan_mode_too() {
    let f = fixture("plan-ask", "yolo");
    // The asked bot has no more tools than the bot that asks.
    tools(&f, "yolo", &["ask", "read", "write", "edit", "shell"]);
    let spec =
        "name='x'\nprovider='s'\nmodel='x'\npolicy='yolo'\ntools=['read','write','edit','shell']\n";
    std::fs::write(f.team.global.join("bots/x.toml"), spec).unwrap();
    allow_everything(&f);
    f.script.calls("lead", vec![ask("x", "change it")]);
    f.script.calls(
        "x",
        vec![
            write("a", "x"),
            ("shell", json!({"command": "touch b"})),
            ("shell", json!({"command": "ls > f"})),
        ],
    );
    f.script.text("x", "could not");
    let mut handle = planned(&f);
    send(&mut handle, message("go")).await;
    finish(&mut handle).await;

    let asked = f.script.requests("x");
    // First protection: its tools are filtered.
    for name in names(&asked[0]) {
        assert!(OFFERED.contains(&name), "{name}");
    }
    assert!(!names(&asked[0]).contains(&"write"));
    assert!(says_plan(&asked[0]));
    // Second: its calls are refused.
    assert_eq!(results(&asked[1].messages), refused(3));
    for file in ["a", "b", "f"] {
        assert!(!f.folder.join(file).exists(), "{file}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_subagent_is_in_plan_mode_too() {
    let f = fixture("plan-sub", "yolo");
    tools(&f, "yolo", &["subagent", "read", "write", "edit", "shell"]);
    allow_everything(&f);
    f.script
        .calls("lead", vec![("subagent", json!({"task": "change a"}))]);
    // The next reply of the model is the copy's.
    f.script.calls(
        "lead",
        vec![
            write("a", "x"),
            ("edit", json!({"path": "a", "old": "x", "new": "y"})),
            ("shell", json!({"command": "touch b"})),
        ],
    );
    f.script.text("lead", "nothing done");
    let mut handle = planned(&f);
    send(&mut handle, message("go")).await;
    finish(&mut handle).await;

    let copy: Vec<Request> = f
        .script
        .requests("lead")
        .into_iter()
        .filter(|r| r.system.contains("You are a subagent"))
        .collect();
    assert_eq!(copy.len(), 2);
    for name in names(&copy[0]) {
        assert!(OFFERED.contains(&name), "{name}");
    }
    assert!(!names(&copy[0]).contains(&"write"));
    assert_eq!(results(&copy[1].messages), refused(3));
    for file in ["a", "b"] {
        assert!(!f.folder.join(file).exists(), "{file}");
    }
}

/// Waits for the provider to have been asked `n` times.
async fn requests(f: &Fixture, n: usize) -> Vec<Request> {
    for _ in 0..500 {
        let all = f.script.requests("lead");
        if all.len() >= n {
            return all;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the model was not asked {n} times");
}

#[tokio::test]
async fn the_mode_is_kept_and_a_change_during_a_turn_counts_from_the_next_step() {
    let f = fixture("plan-hub", "yolo");
    tools(&f, "yolo", ALL);
    let folder = f.folder.to_str().unwrap().to_owned();
    let hub = Hub::new(f.team.clone());
    let id = hub.create("lead", Some(&folder)).unwrap().id;
    assert!(!hub.conversation(id).unwrap().plan);
    assert!(hub.set_plan(id + 1, true).is_err());

    // A turn under way: its first request is made, and held.
    let gate = std::sync::Arc::new(tokio::sync::Semaphore::new(0));
    f.script.on(
        "lead",
        Gate::Held(gate.clone()),
        Reply::Calls(vec![read("a.txt"), write("w", "x")]),
    );
    f.script.text("lead", "done");
    std::fs::write(f.folder.join("a.txt"), "content").unwrap();
    let mut window = hub.open(id).unwrap();
    hub.send(id, "go".into(), None).await.unwrap();
    requests(&f, 1).await;
    let set = hub.set_plan(id, true).unwrap();
    assert!(set.plan);
    gate.add_permits(1);
    loop {
        match window.events.recv().await.unwrap() {
            e if e.ends_turn() => break,
            Event::Error { message } => panic!("{message}"),
            _ => {}
        }
    }
    let all = f.script.requests("lead");
    // The step under way kept its tools, the next one has the list and the line.
    assert!(names(&all[0]).contains(&"write") && !says_plan(&all[0]));
    assert!(!names(&all[1]).contains(&"write") && says_plan(&all[1]));
    // The `read` of the first step ran, the `write` was refused: the mode is
    // read when the call is made.
    assert_eq!(
        results(&all[1].messages),
        vec![ok("content"), (REFUSED.into(), true)]
    );
    assert!(!f.folder.join("w").exists());
    // Kept without the line.
    let history = hub.open(id).unwrap().history;
    for message in &history {
        assert!(
            texts(message).iter().all(|t| !t.starts_with(NOTE)),
            "{message:?}"
        );
    }

    // A server restarted: the setting is read from the database.
    drop((window, hub));
    // The old session ends on its own once nothing holds it.
    tokio::time::sleep(Duration::from_millis(200)).await;
    let hub = Hub::new(f.team.clone());
    assert!(hub.conversation(id).unwrap().plan);
    assert!(
        hub.conversations()
            .unwrap()
            .iter()
            .any(|c| c.id == id && c.plan)
    );
    f.script.text("lead", "again");
    let mut window = hub.open(id).unwrap();
    assert!(window.conversation.plan);
    hub.send(id, "once more".into(), None).await.unwrap();
    while !window.events.recv().await.unwrap().ends_turn() {}
    let last = f.script.requests("lead").pop().unwrap();
    assert!(says_plan(&last) && !names(&last).contains(&"write"));

    // Switched off, the next turn is as any other.
    hub.set_plan(id, false).unwrap();
    f.script.text("lead", "free");
    hub.send(id, "now".into(), None).await.unwrap();
    while !window.events.recv().await.unwrap().ends_turn() {}
    let last = f.script.requests("lead").pop().unwrap();
    assert!(!says_plan(&last) && names(&last).contains(&"write"));
}
