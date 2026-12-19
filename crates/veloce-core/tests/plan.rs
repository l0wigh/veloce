//! Plan mode, with no lock: the tools offered are the usual ones, the calls
//! follow the active profile, the bots called on and the copies are in the mode
//! too, the line for the model, and the change of the mode during a turn.

mod script;

use std::time::Duration;

use script::*;
use serde_json::json;
use veloce_core::hub::Hub;
use veloce_core::{Handle, Session};
use veloce_proto::{ContentPart, Event, Message, Role};
use veloce_providers::Request;

const NOTE: &str = "Plan mode is on: do not implement";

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

#[tokio::test(start_paused = true)]
async fn a_write_in_plan_mode_runs_in_auto_as_it_does_outside() {
    let f = fixture("plan-auto", "auto");
    tools(&f, "auto", ALL);
    f.script.calls("lead", vec![write("a", "x")]);
    f.script.text("lead", "done");
    let mut handle = planned(&f);
    send(&mut handle, message("go")).await;
    let events = finish(&mut handle).await;
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, Event::PermissionAsked { .. })),
        "{events:#?}"
    );
    assert_eq!(std::fs::read_to_string(f.folder.join("a")).unwrap(), "x");
}

#[tokio::test(start_paused = true)]
async fn a_write_in_plan_mode_is_asked_in_strict_as_it_is_outside() {
    let f = fixture("plan-strict", "strict");
    tools(&f, "strict", ALL);
    f.script.calls("lead", vec![write("a", "x")]);
    f.script.text("lead", "done");
    let mut handle = planned(&f);
    send(&mut handle, message("go")).await;
    let events = until(&mut handle, |e| matches!(e, Event::PermissionAsked { .. })).await;
    let Some(Event::PermissionAsked { call_id, .. }) = events.last() else {
        panic!("{events:#?}");
    };
    // Nothing is written before the answer.
    assert!(!f.folder.join("a").exists());
    send(&mut handle, answer(call_id, false)).await;
    finish(&mut handle).await;
    assert!(!f.folder.join("a").exists());
}

#[tokio::test(start_paused = true)]
async fn the_usual_tools_are_offered_and_the_note_comes_with_the_message_only() {
    let f = fixture("plan-tools", "yolo");
    tools(&f, "yolo", ALL);
    f.script.text("lead", "outside plan");
    let mut handle = f.session();
    send(&mut handle, message("first")).await;
    finish(&mut handle).await;
    let normal = f.script.requests("lead").pop().unwrap();
    assert!(names(&normal).contains(&"write") && names(&normal).contains(&"memory_save"));
    assert!(!says_plan(&normal));
    assert!(!names(&normal).contains(&"present_plan"));

    let f = fixture("plan-tools-on", "yolo");
    tools(&f, "yolo", ALL);
    f.script.text("lead", "an answer");
    let mut handle = planned(&f);
    send(&mut handle, message("explore")).await;
    finish(&mut handle).await;
    let request = f.script.requests("lead").pop().unwrap();
    let offered = names(&request);
    // The same tools as outside the mode, and `present_plan` besides.
    for name in names(&normal) {
        assert!(offered.contains(&name), "{name} missing: {offered:?}");
    }
    for name in ["write", "edit", "present_plan"] {
        assert!(offered.contains(&name), "{name} missing: {offered:?}");
    }
    assert!(!offered.contains(&"plan_done"));
    // The note is on the message of the human, and the system prompt is the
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
    tools(&f, "yolo", &["ask", "read", "write", "edit", "shell"]);
    let spec =
        "name='x'\nprovider='s'\nmodel='x'\npolicy='yolo'\ntools=['read','write','edit','shell']\n";
    std::fs::write(f.team.global.join("bots/x.toml"), spec).unwrap();
    f.script.calls("lead", vec![ask("x", "look at it")]);
    f.script.text("x", "seen");
    f.script.text("lead", "done");
    let mut handle = planned(&f);
    send(&mut handle, message("go")).await;
    finish(&mut handle).await;

    let asked = f.script.requests("x");
    assert!(says_plan(&asked[0]));
    // Its tools are its own: nothing is taken away.
    assert!(names(&asked[0]).contains(&"write"));
}

#[tokio::test(start_paused = true)]
async fn a_subagent_keeps_its_tools_in_plan_mode() {
    let f = fixture("plan-sub", "yolo");
    tools(&f, "yolo", &["subagent", "read", "write", "edit", "shell"]);
    f.script
        .calls("lead", vec![("subagent", json!({"task": "look at a"}))]);
    // The next reply of the model is the copy's.
    f.script.text("lead", "seen");
    f.script.text("lead", "done");
    let mut handle = planned(&f);
    send(&mut handle, message("go")).await;
    finish(&mut handle).await;

    let copy: Vec<Request> = f
        .script
        .requests("lead")
        .into_iter()
        .filter(|r| r.system.contains("You are a subagent"))
        .collect();
    assert!(!copy.is_empty());
    assert!(names(&copy[0]).contains(&"write"));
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
    // The step under way had no note, the next one has it; the tools are the same.
    assert!(names(&all[0]).contains(&"write") && !says_plan(&all[0]));
    assert!(names(&all[1]).contains(&"write") && says_plan(&all[1]));
    // Both calls ran: the profile decides, not the mode.
    let done = results(&all[1].messages);
    assert_eq!(done.len(), 2, "{done:?}");
    assert_eq!(done[0], ok("content"));
    assert!(!done[1].1, "{done:?}");
    assert!(f.folder.join("w").exists());
    // Kept without the note.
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
    assert!(says_plan(&last));

    // Switched off, the next turn is as any other.
    hub.set_plan(id, false).unwrap();
    f.script.text("lead", "free");
    hub.send(id, "now".into(), None).await.unwrap();
    while !window.events.recv().await.unwrap().ends_turn() {}
    let last = f.script.requests("lead").pop().unwrap();
    assert!(!says_plan(&last) && names(&last).contains(&"write"));
}
