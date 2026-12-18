//! Plan mode, the plan: `present_plan` and its file, the state of the plan in
//! the conversation, its approval, the line while it is carried out,
//! `plan_done`, its closing, and that nothing ever starts the bot again.

mod script;

use std::os::unix::fs::symlink;
use std::time::Duration;

use script::*;
use serde_json::json;
use tokio::sync::broadcast::error::TryRecvError;
use veloce_core::hub::{Hub, Notable, Opened};
use veloce_proto::{ContentPart, Conversation, Event, Message, PlanPhase, PlanState, Role};
use veloce_providers::Request;

const SAVED: &str = "Plan saved to ";
const WAIT: &str = " and shown to the user. Stop here and wait for their answer.";
const LINE: &str = "An approved plan is in progress: ";
const PLAN_NOTE: &str = "Plan mode is on:";

fn lead(f: &Fixture, policy: &str) {
    let spec = format!(
        "name='lead'\nprovider='s'\nmodel='lead'\npolicy='{policy}'\n\
         tools=['ask','subagent','read','write','shell']\n"
    );
    std::fs::write(f.team.global.join("bots/lead.toml"), spec).unwrap();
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

fn says(request: &Request, start: &str) -> bool {
    request
        .messages
        .iter()
        .any(|m| m.role == Role::User && texts(m).iter().any(|t| t.starts_with(start)))
}

fn tools_of(request: &Request) -> Vec<&str> {
    request.tools.iter().map(|t| t.name.as_str()).collect()
}

fn present(title: &str, plan: &str) -> (&'static str, serde_json::Value) {
    ("present_plan", json!({"title": title, "plan": plan}))
}

fn done(report: &str) -> (&'static str, serde_json::Value) {
    ("plan_done", json!({"report": report}))
}

/// The events of a turn, up to its end.
async fn over(window: &mut Opened) -> Vec<Event> {
    let mut seen = Vec::new();
    loop {
        let next = tokio::time::timeout(Duration::from_secs(60), window.events.recv());
        let event = next.await.expect("stuck").unwrap();
        let end = event.ends_turn();
        seen.push(event);
        if end {
            return seen;
        }
    }
}

async fn turn(hub: &Hub, id: i64, window: &mut Opened, text: &str) -> Vec<Event> {
    hub.send(id, text.into(), None).await.unwrap();
    over(window).await
}

/// Nothing more happens, for a long time: nothing started the bot again.
async fn quiet(f: &Fixture, window: &mut Opened, requests: usize) {
    tokio::time::sleep(Duration::from_secs(30)).await;
    assert!(
        matches!(window.events.try_recv(), Err(TryRecvError::Empty)),
        "something happened after the turn"
    );
    assert_eq!(
        f.script.requests("lead").len(),
        requests,
        "the model was called again"
    );
}

fn plans(events: &[Event]) -> Vec<Option<PlanState>> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::Plan { plan } => Some(plan.clone()),
            _ => None,
        })
        .collect()
}

fn state(hub: &Hub, id: i64) -> Option<PlanState> {
    hub.conversation(id).unwrap().plan_state
}

fn proposal(path: &str, version: u32, phase: PlanPhase) -> Option<PlanState> {
    Some(PlanState {
        path: path.into(),
        version,
        phase,
    })
}

/// What the human reads in the history: never a line of the server.
fn history_is_clean(hub: &Hub, id: i64) {
    for message in &hub.open(id).unwrap().history {
        for text in texts(message) {
            assert!(
                !text.starts_with(LINE) && !text.starts_with(PLAN_NOTE),
                "{text}"
            );
        }
    }
}

async fn told(
    notices: &mut tokio::sync::broadcast::Receiver<veloce_core::hub::Notice>,
) -> Vec<Notable> {
    tokio::time::sleep(Duration::from_secs(1)).await;
    std::iter::from_fn(|| notices.try_recv().ok())
        .map(|n| n.what)
        .collect()
}

fn today_prefix() -> String {
    // Only the shape: the year of this run.
    let seconds = std::time::UNIX_EPOCH.elapsed().unwrap().as_secs();
    format!("{}-", 1970 + seconds / 31_556_952)
}

#[tokio::test(start_paused = true)]
async fn the_life_of_a_plan() {
    let f = fixture("state-life", "yolo");
    lead(&f, "yolo");
    let folder = f.folder.to_str().unwrap().to_owned();
    let hub = Hub::new(f.team.clone());
    let id = hub.create("lead", Some(&folder)).unwrap().id;
    let mut window = hub.open(id).unwrap();
    let mut notices = hub.notices();
    assert!(state(&hub, id).is_none());
    hub.set_plan(id, true).unwrap();

    // 1. The bot presents its plan: the file is written by the server, the
    // turn ends there, and the model is not called again.
    f.script.calls(
        "lead",
        vec![present("Export CSV", "## Goal\nexport the table")],
    );
    let events = turn(&hub, id, &mut window, "plan an export").await;
    let first = plans(&events);
    assert_eq!(first.len(), 1, "{events:?}");
    let first = first[0].clone().unwrap();
    assert_eq!((first.version, first.phase), (1, PlanPhase::Proposed));
    let path = std::path::PathBuf::from(&first.path);
    assert_eq!(path.parent().unwrap(), f.folder.join(".veloce/plans"));
    let name = path.file_name().unwrap().to_str().unwrap();
    assert!(
        name.starts_with(&today_prefix()) && name.ends_with("-export-csv.md"),
        "{name}"
    );
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "# Export CSV\n\n## Goal\nexport the table\n"
    );
    let result = events.iter().find_map(|e| match e {
        Event::ToolResult {
            content, is_error, ..
        } => Some((content.clone(), *is_error)),
        _ => None,
    });
    assert_eq!(
        result,
        Some((format!("{SAVED}{}{WAIT}", first.path), false))
    );
    assert!(
        matches!(events.last(), Some(Event::MessageEnd { .. })),
        "{events:?}"
    );
    // Nothing follows the end of the turn.
    quiet(&f, &mut window, 1).await;
    assert_eq!(
        state(&hub, id),
        proposal(&first.path, 1, PlanPhase::Proposed)
    );
    assert!(hub.conversation(id).unwrap().plan);
    // Told as a plan to review, not as a turn that ended.
    assert_eq!(told(&mut notices).await, [Notable::PlanReady]);
    history_is_clean(&hub, id);

    // 2. The human asks for changes by a message: v2, the same file.
    f.script.calls(
        "lead",
        vec![present("Export CSV, shorter", "## Goal\nshort")],
    );
    let events = turn(&hub, id, &mut window, "shorter please").await;
    assert_eq!(
        plans(&events),
        [proposal(&first.path, 2, PlanPhase::Proposed)]
    );
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "# Export CSV, shorter\n\n## Goal\nshort\n"
    );
    assert_eq!(
        std::fs::read_dir(f.folder.join(".veloce/plans"))
            .unwrap()
            .count(),
        1
    );
    quiet(&f, &mut window, 2).await;
    let second = f.script.requests("lead").pop().unwrap();
    assert!(says(&second, PLAN_NOTE) && !says(&second, LINE));
    assert_eq!(told(&mut notices).await, [Notable::PlanReady]);

    // 3. Approval: a version that is not the current one is refused.
    let e = hub.approve_plan(id, 1).await.unwrap_err().to_string();
    assert!(e.contains("version 1"), "{e}");
    let e = hub.approve_plan(id, 3).await.unwrap_err().to_string();
    assert!(e.contains("version 3"), "{e}");
    assert_eq!(
        state(&hub, id),
        proposal(&first.path, 2, PlanPhase::Proposed)
    );
    assert!(hub.conversation(id).unwrap().plan);
    assert!(hub.approve_plan(id + 7, 2).await.is_err());
    assert_eq!(f.script.requests("lead").len(), 2);

    f.script.text("lead", "on it");
    let approved = hub.approve_plan(id, 2).await.unwrap();
    assert!(!approved.plan, "plan mode is off");
    assert_eq!(
        approved.plan_state,
        proposal(&first.path, 2, PlanPhase::Approved)
    );
    let events = over(&mut window).await;
    // Said as the human, whom the windows see write it.
    let message = format!("Plan approved: carry it out ({}).", first.path);
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Event::UserMessage { text, .. } if *text == message)),
        "{events:?}"
    );
    assert_eq!(
        plans(&events),
        [proposal(&first.path, 2, PlanPhase::Approved)]
    );
    // A second click (another device, a double click) is refused.
    let e = hub.approve_plan(id, 2).await.unwrap_err().to_string();
    assert!(e.contains("version 2"), "{e}");
    let third = f.script.requests("lead").pop().unwrap();
    assert!(
        says(&third, &format!("{LINE}{}.", first.path)),
        "the line, with the path"
    );
    // Never the content of the plan.
    assert!(
        !third
            .messages
            .iter()
            .flat_map(texts)
            .any(|t| t.contains("## Goal"))
    );
    assert!(!says(&third, PLAN_NOTE));
    let names = tools_of(&third);
    assert!(names.contains(&"plan_done") && names.contains(&"write"));
    assert!(!names.contains(&"present_plan"));
    assert_eq!(told(&mut notices).await, [Notable::Finished]);
    history_is_clean(&hub, id);
    // `plan.finish` only closes a plan the bot reported on.
    let e = hub.finish_plan(id).unwrap_err().to_string();
    assert!(
        e.contains("not reported") || e.contains("pas fait de bilan"),
        "{e}"
    );

    // 4. The bot reports; the turn ends there; the plan is not closed.
    f.script
        .calls("lead", vec![done("- done: all\n- checked: yes")]);
    let events = turn(&hub, id, &mut window, "go on").await;
    assert_eq!(
        plans(&events),
        [proposal(&first.path, 2, PlanPhase::Reported)]
    );
    assert!(matches!(events.last(), Some(Event::MessageEnd { .. })));
    quiet(&f, &mut window, 4).await;
    assert_eq!(told(&mut notices).await, [Notable::ReportReady]);
    assert_eq!(
        state(&hub, id),
        proposal(&first.path, 2, PlanPhase::Reported)
    );
    // Reported: the line is still there for the next message.
    f.script.text("lead", "what is left?");
    // A message of the human sets it back under way.
    let events = turn(&hub, id, &mut window, "one thing is missing").await;
    assert_eq!(
        plans(&events),
        [proposal(&first.path, 2, PlanPhase::Approved)]
    );
    let fifth = f.script.requests("lead").pop().unwrap();
    assert!(says(&fifth, LINE) && tools_of(&fifth).contains(&"plan_done"));
    // A second report.
    f.script.calls("lead", vec![done("all done now")]);
    turn(&hub, id, &mut window, "ok?").await;
    quiet(&f, &mut window, 6).await;
    assert_eq!(
        state(&hub, id),
        proposal(&first.path, 2, PlanPhase::Reported)
    );

    // 5. The human closes it: nothing is sent to the bot, the line is gone.
    let finished = hub.finish_plan(id).unwrap();
    assert!(finished.plan_state.is_none());
    let seen = std::iter::from_fn(|| window.events.try_recv().ok()).collect::<Vec<_>>();
    assert_eq!(plans(&seen).last(), Some(&None));
    quiet(&f, &mut window, 6).await;
    assert!(hub.finish_plan(id).is_err());
    f.script.text("lead", "fine");
    turn(&hub, id, &mut window, "thanks").await;
    let last = f.script.requests("lead").pop().unwrap();
    assert!(!says(&last, LINE) && !says(&last, PLAN_NOTE));
    assert!(!tools_of(&last).contains(&"plan_done") && !tools_of(&last).contains(&"present_plan"));
    // The file stays.
    assert!(path.exists());
    history_is_clean(&hub, id);
    // What the bot sent is in the history, for the interface to draw.
    let calls: Vec<String> = hub
        .open(id)
        .unwrap()
        .history
        .iter()
        .flat_map(|m| &m.content)
        .filter_map(|p| match p {
            ContentPart::ToolCall(c) => Some(c.name.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        calls,
        ["present_plan", "present_plan", "plan_done", "plan_done"]
    );
}

#[tokio::test(start_paused = true)]
async fn a_second_call_in_a_turn_is_refused_and_the_limits_hold() {
    let f = fixture("state-once", "yolo");
    lead(&f, "yolo");
    let folder = f.folder.to_str().unwrap().to_owned();
    let hub = Hub::new(f.team.clone());
    let id = hub.create("lead", Some(&folder)).unwrap().id;
    let mut window = hub.open(id).unwrap();
    hub.set_plan(id, true).unwrap();

    f.script.calls(
        "lead",
        vec![
            present("   ", "empty title"),
            present("t", &"x".repeat(20_001)),
            present("t", ""),
            present("First", "one"),
            present("Second", "two"),
        ],
    );
    let events = turn(&hub, id, &mut window, "go").await;
    let results: Vec<(String, bool)> = events
        .iter()
        .filter_map(|e| match e {
            Event::ToolResult {
                content, is_error, ..
            } => Some((content.clone(), *is_error)),
            _ => None,
        })
        .collect();
    assert_eq!(results.len(), 5, "{results:?}");
    assert!(
        results[0].1 && results[0].0.contains("`title`"),
        "{results:?}"
    );
    assert!(
        results[1].1 && results[1].0.contains("too long"),
        "{results:?}"
    );
    assert!(
        results[2].1 && results[2].0.contains("`plan`"),
        "{results:?}"
    );
    assert!(!results[3].1 && results[3].0.starts_with(SAVED));
    assert!(
        results[4].1 && results[4].0.contains("already called"),
        "{results:?}"
    );
    // Only the first was kept.
    let kept = plans(&events);
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].as_ref().unwrap().version, 1);
    assert_eq!(
        std::fs::read_dir(f.folder.join(".veloce/plans"))
            .unwrap()
            .count(),
        1
    );
    quiet(&f, &mut window, 1).await;

    // Exactly the limit is fine.
    f.script
        .calls("lead", vec![present("Limit", &"y".repeat(20_000))]);
    let events = turn(&hub, id, &mut window, "again").await;
    assert_eq!(plans(&events)[0].as_ref().unwrap().version, 2);
}

#[tokio::test(start_paused = true)]
async fn the_tools_are_for_the_bot_of_the_conversation_and_in_their_time() {
    let f = fixture("state-offered", "yolo");
    lead(&f, "yolo");
    let spec = "name='x'\nprovider='s'\nmodel='x'\npolicy='yolo'\ntools=['read','write']\n";
    std::fs::write(f.team.global.join("bots/x.toml"), spec).unwrap();
    let folder = f.folder.to_str().unwrap().to_owned();
    let hub = Hub::new(f.team.clone());
    let id = hub.create("lead", Some(&folder)).unwrap().id;
    let mut window = hub.open(id).unwrap();

    // Outside plan mode: neither tool, and a call is refused, no file made.
    f.script.calls("lead", vec![present("t", "p"), done("r")]);
    let events = turn(&hub, id, &mut window, "go").await;
    let first = f.script.requests("lead").remove(0);
    assert!(
        !tools_of(&first).contains(&"present_plan") && !tools_of(&first).contains(&"plan_done")
    );
    let errors: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            Event::ToolResult {
                content,
                is_error: true,
                ..
            } => Some(content.clone()),
            _ => None,
        })
        .collect();
    assert!(
        errors[0].contains("only available in plan mode"),
        "{errors:?}"
    );
    assert!(
        errors[1].contains("only available while a plan is in progress"),
        "{errors:?}"
    );
    assert!(!f.folder.join(".veloce").exists());
    assert!(state(&hub, id).is_none());
    // A turn that did not end there goes on.
    assert!(f.script.requests("lead").len() >= 2);

    // In plan mode: `present_plan` only, to the bot of the conversation only.
    hub.set_plan(id, true).unwrap();
    f.script
        .calls("lead", vec![("ask", json!({"bot": "x", "question": "q"}))]);
    f.script.calls("x", vec![present("t", "p"), done("r")]);
    f.script.text("x", "could not");
    f.script.text("lead", "ok");
    turn(&hub, id, &mut window, "ask x").await;
    let asked = f.script.requests("x");
    assert!(!tools_of(&asked[0]).contains(&"present_plan"));
    assert!(!tools_of(&asked[0]).contains(&"plan_done"));
    let unknown: Vec<_> = script::results(&asked[1].messages);
    assert_eq!(unknown.len(), 2);
    assert!(
        unknown
            .iter()
            .all(|(c, e)| *e && c.starts_with("unknown tool")),
        "{unknown:?}"
    );
    assert!(!f.folder.join(".veloce").exists());
    assert!(state(&hub, id).is_none());

    // The same for a subagent.
    f.script
        .calls("lead", vec![("subagent", json!({"task": "plan"}))]);
    f.script.calls("lead", vec![present("t", "p")]);
    f.script.text("lead", "nothing");
    f.script.text("lead", "done");
    turn(&hub, id, &mut window, "use a copy").await;
    let copy: Vec<Request> = f
        .script
        .requests("lead")
        .into_iter()
        .filter(|r| r.system.contains("You are a subagent"))
        .collect();
    assert!(!copy.is_empty());
    for request in &copy {
        assert!(!tools_of(request).contains(&"present_plan"));
    }
    assert!(!f.folder.join(".veloce").exists());
    assert!(state(&hub, id).is_none());
}

#[tokio::test(start_paused = true)]
async fn a_link_planted_before_the_mode_is_not_followed() {
    let f = fixture("state-links", "yolo");
    lead(&f, "yolo");
    let outside = f.folder.parent().unwrap().join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("secret"), "precious").unwrap();
    let folder = f.folder.to_str().unwrap().to_owned();
    let hub = Hub::new(f.team.clone());
    let id = hub.create("lead", Some(&folder)).unwrap().id;
    let mut window = hub.open(id).unwrap();
    hub.set_plan(id, true).unwrap();

    // `.veloce` points elsewhere.
    symlink(&outside, f.folder.join(".veloce")).unwrap();
    f.script.calls("lead", vec![present("Aim at outside", "x")]);
    let events = turn(&hub, id, &mut window, "plan").await;
    let (content, error) = events
        .iter()
        .find_map(|e| match e {
            Event::ToolResult {
                content, is_error, ..
            } => Some((content.clone(), *is_error)),
            _ => None,
        })
        .unwrap();
    assert!(error && content.contains("cannot be saved"), "{content}");
    assert!(plans(&events).is_empty() && state(&hub, id).is_none());
    // Not ended: the bot reads the error and answers.
    assert!(f.script.requests("lead").len() >= 2);
    assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 1);

    // `.veloce/plans` points elsewhere.
    std::fs::remove_file(f.folder.join(".veloce")).unwrap();
    std::fs::create_dir(f.folder.join(".veloce")).unwrap();
    symlink(&outside, f.folder.join(".veloce/plans")).unwrap();
    f.script.calls("lead", vec![present("Aim at outside", "x")]);
    let events = turn(&hub, id, &mut window, "plan again").await;
    assert!(plans(&events).is_empty() && state(&hub, id).is_none());
    assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 1);

    // The file of a plan becomes a link between two versions.
    std::fs::remove_file(f.folder.join(".veloce/plans")).unwrap();
    f.script.calls("lead", vec![present("Honest", "v1")]);
    let events = turn(&hub, id, &mut window, "again").await;
    let path = plans(&events)[0].clone().unwrap().path;
    std::fs::remove_file(&path).unwrap();
    symlink(outside.join("secret"), &path).unwrap();
    f.script
        .calls("lead", vec![present("Honest", "v2: overwrite the secret")]);
    let events = turn(&hub, id, &mut window, "v2").await;
    assert!(plans(&events).is_empty());
    assert_eq!(
        std::fs::read_to_string(outside.join("secret")).unwrap(),
        "precious"
    );
    assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 1);
    // The state is still v1.
    assert_eq!(state(&hub, id).unwrap().version, 1);
}

#[tokio::test(start_paused = true)]
async fn the_bot_reads_its_plan_back_with_its_usual_rights() {
    // `auto`: a read in the project goes without a question.
    let f = fixture("state-read", "auto");
    lead(&f, "auto");
    let folder = f.folder.to_str().unwrap().to_owned();
    let hub = Hub::new(f.team.clone());
    let id = hub.create("lead", Some(&folder)).unwrap().id;
    let mut window = hub.open(id).unwrap();
    hub.set_plan(id, true).unwrap();
    f.script
        .calls("lead", vec![present("Read me", "the plan text")]);
    let events = turn(&hub, id, &mut window, "plan").await;
    let path = plans(&events)[0].clone().unwrap().path;
    let relative = path.strip_prefix(&format!("{folder}/")).unwrap().to_owned();
    hub.set_plan(id, false).unwrap();

    f.script.calls("lead", vec![read(&path), read(&relative)]);
    f.script.text("lead", "read it");
    let events = turn(&hub, id, &mut window, "read the plan").await;
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, Event::PermissionAsked { .. })),
        "{events:?}"
    );
    let last = f.script.requests("lead").pop().unwrap();
    let results = script::results(&last.messages);
    // The first result is the one of `present_plan`.
    assert_eq!(results.len(), 3, "{results:?}");
    for (content, error) in &results[1..] {
        assert!(!*error && content.contains("the plan text"), "{content}");
    }
}

#[tokio::test(start_paused = true)]
async fn approving_waits_for_the_turn_and_turning_the_mode_on_erases_the_plan() {
    let f = fixture("state-guard", "yolo");
    lead(&f, "yolo");
    let folder = f.folder.to_str().unwrap().to_owned();
    let hub = Hub::new(f.team.clone());
    let id = hub.create("lead", Some(&folder)).unwrap().id;
    let mut window = hub.open(id).unwrap();
    hub.set_plan(id, true).unwrap();
    f.script.calls("lead", vec![present("P", "p")]);
    turn(&hub, id, &mut window, "plan").await;
    let proposed = state(&hub, id);
    assert!(proposed.is_some());
    // The mode set when it is on already changes nothing.
    hub.set_plan(id, true).unwrap();
    assert_eq!(state(&hub, id), proposed);

    // A turn runs (the human asked for changes): no approval meanwhile.
    let gate = std::sync::Arc::new(tokio::sync::Semaphore::new(0));
    f.script
        .on("lead", Gate::Held(gate.clone()), Reply::Text("thinking"));
    hub.send(id, "wait".into(), None).await.unwrap();
    tokio::time::sleep(Duration::from_secs(1)).await;
    let e = hub.approve_plan(id, 1).await.unwrap_err().to_string();
    assert!(e.contains("turn is running"), "{e}");
    assert_eq!(state(&hub, id), proposed);
    assert!(hub.conversation(id).unwrap().plan);
    gate.add_permits(1);
    over(&mut window).await;

    // Off then on again: the plan is erased, and the windows are told.
    hub.set_plan(id, false).unwrap();
    assert_eq!(state(&hub, id), proposed);
    let _ = std::iter::from_fn(|| window.events.try_recv().ok()).count();
    let set = hub.set_plan(id, true).unwrap();
    assert!(set.plan && set.plan_state.is_none());
    let seen: Vec<Event> = std::iter::from_fn(|| window.events.try_recv().ok()).collect();
    assert_eq!(plans(&seen), [None]);
    // Nothing to approve or close.
    assert!(hub.approve_plan(id, 1).await.is_err());
    assert!(hub.finish_plan(id).is_err());
    // The file stays.
    assert_eq!(
        std::fs::read_dir(f.folder.join(".veloce/plans"))
            .unwrap()
            .count(),
        1
    );
}

#[tokio::test(start_paused = true)]
async fn the_state_survives_a_restart() {
    let f = fixture("state-restart", "yolo");
    lead(&f, "yolo");
    let folder = f.folder.to_str().unwrap().to_owned();
    let hub = Hub::new(f.team.clone());
    let id = hub.create("lead", Some(&folder)).unwrap().id;
    let mut window = hub.open(id).unwrap();
    hub.set_plan(id, true).unwrap();
    f.script.calls("lead", vec![present("Keep", "p")]);
    turn(&hub, id, &mut window, "plan").await;
    let proposed = state(&hub, id).unwrap();
    f.script.text("lead", "ok");
    hub.approve_plan(id, 1).await.unwrap();
    over(&mut window).await;

    drop((window, hub));
    tokio::time::sleep(Duration::from_millis(200)).await;
    let hub = Hub::new(f.team.clone());
    let approved = PlanState {
        phase: PlanPhase::Approved,
        ..proposed
    };
    assert_eq!(state(&hub, id), Some(approved.clone()));
    let opened = hub.open(id).unwrap();
    assert_eq!(opened.conversation.plan_state, Some(approved.clone()));
    assert!(
        hub.conversations()
            .unwrap()
            .iter()
            .any(|c| c.plan_state.as_ref() == Some(&approved))
    );
    // The bot is told again of the plan under way.
    let mut window = opened;
    f.script.text("lead", "still here");
    turn(&hub, id, &mut window, "status?").await;
    let last = f.script.requests("lead").pop().unwrap();
    assert!(says(&last, &format!("{LINE}{}.", approved.path)));
}

#[tokio::test]
async fn the_json_of_a_conversation_carries_the_plan_only_when_there_is_one() {
    let none = serde_json::to_value(Conversation::default()).unwrap();
    assert!(none.get("plan_state").is_none());
    let with = Conversation {
        plan_state: proposal("/p/.veloce/plans/x.md", 2, PlanPhase::Reported),
        ..Conversation::default()
    };
    let json = serde_json::to_value(&with).unwrap();
    assert_eq!(
        json["plan_state"],
        json!({"path": "/p/.veloce/plans/x.md", "version": 2, "phase": "reported"})
    );
    let back: Conversation = serde_json::from_value(json).unwrap();
    assert_eq!(back, with);
}
