//! Copilot mode: the line for the model at each step, never kept, for the bots
//! called on and the copies too, with the usual tools; its change during a
//! turn; and that it excludes plan mode and a goal.

mod script;

use std::sync::Arc;
use std::time::Duration;

use script::*;
use serde_json::json;
use tokio::sync::Semaphore;
use veloce_core::hub::{Hub, Opened};
use veloce_proto::{
    ContentPart, GoalPhase, GoalReason, GoalState, Message, PlanPhase, PlanState, Reply as R, Role,
};
use veloce_providers::Request;

const NOTE: &str = "Copilot mode is on:";
const PLAN_NOTE: &str = "Plan mode is on:";

const ALL: &[&str] = &[
    "ask", "subagent", "read", "write", "edit", "shell", "memory", "skills",
];

fn lead(f: &Fixture) {
    let spec = format!(
        "name='lead'\nprovider='s'\nmodel='lead'\npolicy='yolo'\ntools={}\n",
        json!(ALL)
    );
    std::fs::write(f.team.global.join("bots/lead.toml"), spec).unwrap();
}

struct Setup {
    f: Fixture,
    hub: Hub,
    id: i64,
    window: Opened,
}

fn setup(name: &str) -> Setup {
    let f = fixture(name, "yolo");
    lead(&f);
    std::fs::write(f.folder.join("a.txt"), "content").unwrap();
    let folder = f.folder.to_str().unwrap().to_owned();
    let hub = Hub::new(f.team.clone());
    let id = hub.create("lead", Some(&folder)).unwrap().id;
    let window = hub.open(id).unwrap();
    Setup { f, hub, id, window }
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

fn names(request: &Request) -> Vec<&str> {
    let mut names: Vec<&str> = request.tools.iter().map(|t| t.name.as_str()).collect();
    names.sort_unstable();
    names
}

async fn over(window: &mut Opened) {
    loop {
        let next = tokio::time::timeout(Duration::from_secs(600), window.events.recv());
        if next.await.expect("stuck").unwrap().ends_turn() {
            return;
        }
    }
}

async fn turn(s: &mut Setup, text: &str) {
    s.hub.send(s.id, text.into(), None).await.unwrap();
    over(&mut s.window).await;
}

async fn asked(f: &Fixture, bot: &str, n: usize) -> Vec<Request> {
    for _ in 0..1000 {
        let all = f.script.requests(bot);
        if all.len() >= n {
            return all;
        }
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    panic!("`{bot}` was not asked {n} times");
}

fn goal(s: &Setup) -> (GoalPhase, Option<GoalReason>) {
    let goal = s.hub.conversation(s.id).unwrap().goal_state.unwrap();
    (goal.phase, goal.reason)
}

fn change_goal(s: &Setup, change: impl FnOnce(&mut GoalState)) {
    s.f.store
        .change_goal_state(s.id, |g| {
            Ok(g.map(|mut g| {
                change(&mut g);
                g
            }))
        })
        .unwrap();
}

fn proposed(s: &Setup) -> PlanState {
    let plan = PlanState {
        path: "/p/x.md".into(),
        version: 1,
        phase: PlanPhase::Proposed,
    };
    s.f.store
        .change_plan_state(s.id, |_| Ok(Some(plan.clone())))
        .unwrap();
    plan
}

fn refused<T>(result: Result<T, impl std::fmt::Display>) {
    let error = result.err().expect("accepted").to_string();
    assert!(error.contains("copilot"), "{error}");
}

#[tokio::test(start_paused = true)]
async fn the_note_comes_at_each_step_is_not_kept_and_the_tools_are_the_same() {
    let mut s = setup("copilot-note");
    turn(&mut s, "outside").await;
    let normal = s.f.script.requests("lead").pop().unwrap();
    assert!(!says(&normal, NOTE));

    s.hub.set_copilot(s.id, true).unwrap();
    s.f.script.calls("lead", vec![read("a.txt")]);
    s.f.script.calls("lead", vec![write("w", "x")]);
    s.f.script.text("lead", "done");
    turn(&mut s, "go").await;
    let requests = s.f.script.requests("lead");
    assert_eq!(requests.len(), 4);
    for request in &requests[1..] {
        assert!(says(request, NOTE));
        assert_eq!(names(request), names(&normal));
        assert_eq!(request.system, normal.system);
    }
    // No lock: the write ran.
    assert_eq!(std::fs::read_to_string(s.f.folder.join("w")).unwrap(), "x");
    let kept = s.f.store.load(&format!("chat#{}", s.id)).unwrap().1;
    for (_, message) in &kept {
        assert!(
            texts(message).iter().all(|t| !t.starts_with(NOTE)),
            "{message:?}"
        );
    }

    // Kept by a server that starts again, and when the file of the bot changes.
    drop(s.window);
    drop(s.hub);
    tokio::time::sleep(Duration::from_secs(1)).await;
    s.hub = Hub::new(s.f.team.clone());
    s.window = s.hub.open(s.id).unwrap();
    assert!(s.hub.conversation(s.id).unwrap().copilot);
    turn(&mut s, "after a restart").await;
    assert!(says(&s.f.script.requests("lead").pop().unwrap(), NOTE));
    let file = s.f.team.global.join("bots/lead.toml");
    let spec = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, format!("{spec}persona='changed'\n")).unwrap();
    turn(&mut s, "after a change").await;
    assert!(says(&s.f.script.requests("lead").pop().unwrap(), NOTE));
}

#[tokio::test(start_paused = true)]
async fn a_message_said_out_loud_comes_with_the_note_too() {
    let mut s = setup("copilot-spoken");
    s.hub.set_copilot(s.id, true).unwrap();
    s.hub
        .say(s.id, "go".into(), None, Vec::new())
        .await
        .unwrap();
    over(&mut s.window).await;
    let request = s.f.script.requests("lead").pop().unwrap();
    assert!(says(&request, NOTE));
    let mut parts = request.messages.iter().flat_map(|m| &m.content);
    assert!(parts.any(|p| *p == ContentPart::Spoken));
}

#[tokio::test(start_paused = true)]
async fn bots_called_on_and_copies_are_in_copilot_mode_too() {
    let mut s = setup("copilot-lent");
    s.hub.set_copilot(s.id, true).unwrap();
    s.f.script.calls("lead", vec![ask("x", "look")]);
    s.f.script.text("x", "seen");
    s.f.script
        .calls("lead", vec![("subagent", json!({"task": "look"}))]);
    // The next reply of the model is the copy's.
    s.f.script.text("lead", "seen");
    s.f.script.calls(
        "lead",
        vec![("ask", json!({"bot": "y", "question": "q", "wait": false}))],
    );
    s.f.script.text("lead", "done");
    turn(&mut s, "go").await;

    let x = asked(&s.f, "x", 1).await;
    assert!(says(&x[0], NOTE));
    assert!(names(&x[0]).contains(&"write"));
    assert!(says(&asked(&s.f, "y", 1).await[0], NOTE));
    let copies: Vec<Request> =
        s.f.script
            .requests("lead")
            .into_iter()
            .filter(|r| r.system.contains("You are a subagent"))
            .collect();
    assert!(!copies.is_empty());
    assert!(copies.iter().all(|r| says(r, NOTE)));
}

#[tokio::test(start_paused = true)]
async fn a_change_during_a_turn_counts_from_the_next_step() {
    let mut s = setup("copilot-during");
    for (on, text) in [(true, "go"), (false, "again")] {
        let held = Arc::new(Semaphore::new(0));
        s.f.script.on(
            "lead",
            Gate::Held(held.clone()),
            Reply::Calls(vec![read("a.txt")]),
        );
        let before = s.f.script.requests("lead").len();
        s.hub.send(s.id, text.into(), None).await.unwrap();
        let first = asked(&s.f, "lead", before + 1).await.pop().unwrap();
        assert_eq!(says(&first, NOTE), !on);
        s.hub.set_copilot(s.id, on).unwrap();
        held.add_permits(1);
        over(&mut s.window).await;
        let next = s.f.script.requests("lead").pop().unwrap();
        assert_eq!(says(&next, NOTE), on);
    }
}

#[tokio::test(start_paused = true)]
async fn an_answer_to_questions_comes_with_the_note() {
    let mut s = setup("copilot-questions");
    s.hub.set_copilot(s.id, true).unwrap();
    s.f.script.calls(
        "lead",
        vec![(
            "ask_user",
            json!({"questions": [{"title": "Which?", "kind": "single", "options": ["a", "b"]}]}),
        )],
    );
    turn(&mut s, "go").await;
    let call = format!("c{}-0", s.f.script.requests("lead").len());
    let reply = R::Choices {
        selected: vec!["a".into()],
        other: None,
    };
    s.hub
        .answer_questions(s.id, call, vec![reply], None)
        .await
        .unwrap();
    over(&mut s.window).await;
    assert!(says(&s.f.script.requests("lead")[1], NOTE));
}

#[tokio::test(start_paused = true)]
async fn copilot_and_plan_mode_exclude_each_other_and_the_plan_stays() {
    let mut s = setup("copilot-plan");
    s.hub.set_plan(s.id, true).unwrap();
    let plan = proposed(&s);
    let now = s.hub.set_copilot(s.id, true).unwrap();
    assert!(now.copilot && !now.plan);
    assert_eq!(now.plan_state, Some(plan.clone()));
    turn(&mut s, "go").await;
    let last = s.f.script.requests("lead").pop().unwrap();
    assert!(says(&last, NOTE) && !says(&last, PLAN_NOTE));

    let now = s.hub.set_plan(s.id, true).unwrap();
    assert!(now.plan && !now.copilot);
    turn(&mut s, "plan").await;
    let last = s.f.script.requests("lead").pop().unwrap();
    assert!(!says(&last, NOTE) && says(&last, PLAN_NOTE));

    // Turning either off leaves the other off.
    let now = s.hub.set_plan(s.id, false).unwrap();
    assert!(!now.plan && !now.copilot);

    // A plan may still be approved: the mode stays on.
    proposed(&s);
    s.hub.set_copilot(s.id, true).unwrap();
    let now = s.hub.approve_plan(s.id, 1).await.unwrap();
    assert!(now.copilot && !now.plan);
    over(&mut s.window).await;
}

#[tokio::test(start_paused = true)]
async fn copilot_pauses_the_goal_which_is_refused_until_the_mode_is_off() {
    let mut s = setup("copilot-goal");
    let held = Arc::new(Semaphore::new(0));
    s.f.script
        .on("lead", Gate::Held(held.clone()), Reply::Text("one part"));
    s.hub
        .start_goal(s.id, "Go on".into(), 20, None, None, None)
        .await
        .unwrap();
    asked(&s.f, "lead", 1).await;
    s.hub.set_copilot(s.id, true).unwrap();
    let paused = (GoalPhase::Paused, Some(GoalReason::Copilot));
    assert_eq!(goal(&s), paused);
    // The turn under way ends, and nothing follows it.
    held.add_permits(1);
    over(&mut s.window).await;
    tokio::time::sleep(Duration::from_secs(600)).await;
    assert_eq!(s.f.script.requests("lead").len(), 1);

    refused(s.hub.resume_goal(s.id).await);
    refused(
        s.hub
            .start_goal(s.id, "Other".into(), 5, None, None, None)
            .await,
    );
    assert_eq!(goal(&s), paused);

    // A message does not bring back a goal that waits.
    change_goal(&s, |g| g.reason = Some(GoalReason::Waiting));
    turn(&mut s, "a question").await;
    assert_eq!(goal(&s), (GoalPhase::Paused, Some(GoalReason::Waiting)));
    tokio::time::sleep(Duration::from_secs(600)).await;
    assert_eq!(s.f.script.requests("lead").len(), 2);

    // A plan to approve with a goal is refused too, and stays to approve.
    change_goal(&s, |g| g.phase = GoalPhase::Stopped);
    let plan = proposed(&s);
    refused(
        s.hub
            .start_goal(s.id, "Run it".into(), 5, None, None, Some(1))
            .await,
    );
    let now = s.hub.conversation(s.id).unwrap();
    assert_eq!(now.plan_state, Some(plan));
    assert!(now.copilot);
    assert_eq!(goal(&s).0, GoalPhase::Stopped);
    s.f.store.change_plan_state(s.id, |_| Ok(None)).unwrap();

    // Off, the goal is resumed.
    s.hub.set_copilot(s.id, false).unwrap();
    s.hub.resume_goal(s.id).await.unwrap();
    let request = asked(&s.f, "lead", 3).await.pop().unwrap();
    assert!(!says(&request, NOTE));
}
