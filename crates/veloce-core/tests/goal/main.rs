//! Goal mode: the server starts a new turn each time one ends, until the bot
//! reports with `goal_done` or a stop is reached.

#[path = "../script/mod.rs"]
mod script;

mod check;
mod kept;
mod planning;
mod resume;
mod wait;

use std::sync::Arc;
use std::time::Duration;

use script::*;
use serde_json::{Value, json};
use tokio::sync::Semaphore;
use veloce_core::TaskStore;
use veloce_core::hub::{Hub, Notable, Opened};
use veloce_proto::{
    Activity, ContentPart, ConversationState, Event, GoalPhase, GoalReason, GoalState, Message,
    PlanPhase, PlanState, Reply as Rep, Role,
};
use veloce_providers::Request;

const TURNS: u32 = 20;

fn lead(f: &Fixture, extra: &str) {
    let spec = format!(
        "name='lead'\nprovider='s'\nmodel='lead'\njudge_model='checker'\npolicy='yolo'\n\
         tools=['ask','subagent','read','write']\n{extra}"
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
    lead(&f, "");
    let folder = f.folder.to_str().unwrap().to_owned();
    let hub = Hub::new(f.team.clone());
    let id = hub.create("lead", Some(&folder)).unwrap().id;
    let window = hub.open(id).unwrap();
    Setup { f, hub, id, window }
}

fn done(report: &'static str) -> (&'static str, Value) {
    ("goal_done", json!({"report": report}))
}

/// One turn that works: a tool call, then a word.
fn works(f: &Fixture, word: &'static str) {
    f.script.calls("lead", vec![read("a.txt")]);
    f.script.text("lead", word);
}

fn tools_of(request: &Request) -> Vec<&str> {
    request.tools.iter().map(|t| t.name.as_str()).collect()
}

async fn next(window: &mut Opened) -> Event {
    let next = tokio::time::timeout(Duration::from_secs(3600), window.events.recv());
    next.await.expect("stuck").unwrap()
}

/// Events up to the goal reaching `phase`, and then the end of the turn.
async fn until_phase(window: &mut Opened, phase: GoalPhase) -> Vec<Event> {
    let mut seen = Vec::new();
    let mut reached = false;
    loop {
        let event = next(window).await;
        reached |= matches!(&event, Event::Goal { goal: Some(g) } if g.phase == phase);
        let end = event.ends_turn();
        seen.push(event);
        if reached && end {
            return seen;
        }
    }
}

/// A turn that ends, with whatever it showed.
async fn one_turn(window: &mut Opened) -> Vec<Event> {
    let mut seen = Vec::new();
    loop {
        let event = next(window).await;
        let end = event.ends_turn();
        seen.push(event);
        if end {
            return seen;
        }
    }
}

fn goal(hub: &Hub, id: i64) -> GoalState {
    hub.conversation(id).unwrap().goal_state.expect("no goal")
}

fn history(hub: &Hub, id: i64) -> Vec<Message> {
    hub.open(id).unwrap().history
}

fn nudges(messages: &[Message]) -> Vec<String> {
    messages
        .iter()
        .flat_map(|m| &m.content)
        .filter_map(|p| match p {
            ContentPart::GoalNudge(n) => Some(n.text.clone()),
            _ => None,
        })
        .collect()
}

async fn told(
    notices: &mut tokio::sync::broadcast::Receiver<veloce_core::hub::Notice>,
) -> Vec<Notable> {
    tokio::time::sleep(Duration::from_secs(1)).await;
    std::iter::from_fn(|| notices.try_recv().ok())
        .map(|n| n.what)
        .collect()
}

async fn start(hub: &Hub, id: i64, objective: &str) {
    hub.start_goal(id, objective.into(), TURNS, None, None, None)
        .await
        .unwrap();
}

fn activities(rx: &mut tokio::sync::broadcast::Receiver<Activity>) -> Vec<Activity> {
    std::iter::from_fn(|| rx.try_recv().ok()).collect()
}

fn reason(hub: &Hub, id: i64) -> (GoalPhase, Option<GoalReason>) {
    let g = goal(hub, id);
    (g.phase, g.reason)
}

#[tokio::test(start_paused = true)]
async fn the_bot_is_started_again_until_it_reports() {
    let Setup {
        f,
        hub,
        id,
        mut window,
    } = setup("loop");
    // Outside a goal, the tool is not offered.
    f.script.text("lead", "hello");
    hub.send(id, "hi".into(), None).await.unwrap();
    one_turn(&mut window).await;
    assert!(!tools_of(&f.script.requests("lead")[0]).contains(&"goal_done"));

    let mut notices = hub.notices();
    let mut watch = hub.watch();
    works(&f, "one");
    works(&f, "two");
    f.script.calls("lead", vec![done("All 38 files moved")]);
    start(&hub, id, "Migrate the tests").await;
    let events = until_phase(&mut window, GoalPhase::Reported).await;

    let turns: Vec<u32> = events
        .iter()
        .filter_map(|e| match e {
            Event::Nudged { nudge } => Some(nudge.turn),
            _ => None,
        })
        .collect();
    assert_eq!(turns, [2, 3], "{events:?}");
    let g = goal(&hub, id);
    assert_eq!((g.phase, g.turn), (GoalPhase::Reported, 3));
    assert_eq!(g.report.as_deref(), Some("All 38 files moved"));
    // Those of the bot, and one of the reviewer for each turn.
    assert_eq!((g.spent_microusd > 0, g.priced_calls), (true, 5 + 3));

    // 2 + 2 + 1 requests, with the tool from the first one on.
    let requests = f.script.requests("lead");
    assert_eq!(requests.len(), 1 + 5);
    assert!(tools_of(&requests[1]).contains(&"goal_done"));
    // The nudges are in the history, as lines of the server and not as text.
    let h = history(&hub, id);
    let lines = nudges(&h);
    assert_eq!(lines.len(), 2);
    assert!(lines[0].starts_with("Keep working toward the goal: Migrate the tests. Turn 2 of 20."));
    assert!(lines[1].contains("Turn 3 of 20") && lines[1].contains("`goal_done`"));
    assert!(lines[1].contains("`ask_user`"));
    let seen = &requests[3].messages;
    assert!(seen.iter().any(|m| {
        m.role == Role::User
            && m.content
                .iter()
                .any(|p| matches!(p, ContentPart::GoalNudge(_)))
    }));
    // Told once, at the end: neither a turn nor the last one is.
    assert_eq!(told(&mut notices).await, [Notable::GoalReported]);
    // Never idle between two turns of a goal.
    let all = activities(&mut watch);
    let running = all
        .iter()
        .position(|a| a.state == ConversationState::Running)
        .expect("never running");
    let between = &all[running..all.len() - 1];
    assert!(
        between
            .iter()
            .all(|a| a.state != ConversationState::Idle || a.goal != Some(GoalPhase::Running)),
        "{all:?}"
    );
    let last = all.last().unwrap();
    assert_eq!(
        (last.state, last.goal),
        (ConversationState::Idle, Some(GoalPhase::Reported))
    );

    // The human confirms; the tool goes away with the goal.
    hub.close_goal(id).unwrap();
    assert_eq!(goal(&hub, id).phase, GoalPhase::Done);
    f.script.text("lead", "bye");
    hub.send(id, "thanks".into(), None).await.unwrap();
    one_turn(&mut window).await;
    let after = f.script.requests("lead");
    assert!(!tools_of(after.last().unwrap()).contains(&"goal_done"));
    assert_eq!(goal(&hub, id).phase, GoalPhase::Done);
}

#[tokio::test(start_paused = true)]
async fn a_message_leaves_a_report_as_it_is_and_the_human_starts_it_again() {
    let Setup {
        f,
        hub,
        id,
        mut window,
    } = setup("report-answer");
    f.script.calls("lead", vec![done("done")]);
    hub.start_goal(id, "Do it".into(), 1, None, None, None)
        .await
        .unwrap();
    until_phase(&mut window, GoalPhase::Reported).await;
    // An ordinary turn: not counted, not followed by another.
    f.script.text("lead", "you are welcome");
    hub.send(id, "thanks".into(), None).await.unwrap();
    one_turn(&mut window).await;
    tokio::time::sleep(Duration::from_secs(600)).await;
    assert_eq!(f.script.requests("lead").len(), 2);
    let g = goal(&hub, id);
    assert_eq!((g.phase, g.turn), (GoalPhase::Reported, 1));
    assert_eq!(g.report.as_deref(), Some("done"));

    works(&f, "the edge cases");
    f.script.calls("lead", vec![done("really done")]);
    let resumed = hub.resume_goal(id).await.unwrap().goal_state.unwrap();
    assert_eq!(resumed.report, None);
    until_phase(&mut window, GoalPhase::Reported).await;
    let g = goal(&hub, id);
    assert_eq!(g.report.as_deref(), Some("really done"));
    assert_eq!((g.turn, g.max_turns), (3, 1 + TURNS));
}

#[tokio::test(start_paused = true)]
async fn the_turns_run_out() {
    let Setup {
        f,
        hub,
        id,
        mut window,
    } = setup("turns");
    let mut notices = hub.notices();
    works(&f, "one");
    works(&f, "two");
    works(&f, "three");
    hub.start_goal(id, "Go on".into(), 2, None, None, None)
        .await
        .unwrap();
    until_phase(&mut window, GoalPhase::Stopped).await;
    assert_eq!(
        reason(&hub, id),
        (GoalPhase::Stopped, Some(GoalReason::Turns))
    );
    assert_eq!(goal(&hub, id).turn, 2);
    assert_eq!(f.script.requests("lead").len(), 4);
    assert_eq!(
        told(&mut notices).await,
        [Notable::GoalStopped(GoalReason::Turns)]
    );
    // Nothing starts it again.
    tokio::time::sleep(Duration::from_secs(600)).await;
    assert_eq!(f.script.requests("lead").len(), 4);
}

#[tokio::test(start_paused = true)]
async fn two_turns_without_a_tool_call_stop_it() {
    let Setup {
        f,
        hub,
        id,
        mut window,
    } = setup("idle");
    f.script.text("lead", "I am thinking");
    f.script.text("lead", "still thinking");
    f.script.text("lead", "never asked");
    start(&hub, id, "Go on").await;
    until_phase(&mut window, GoalPhase::Stopped).await;
    assert_eq!(
        reason(&hub, id),
        (GoalPhase::Stopped, Some(GoalReason::NoProgress))
    );
    assert_eq!(f.script.requests("lead").len(), 2);
}

#[tokio::test(start_paused = true)]
async fn three_errors_in_a_row_stop_it_and_a_good_turn_resets_the_count() {
    let Setup {
        f,
        hub,
        id,
        mut window,
    } = setup("errors");
    let mut notices = hub.notices();
    for _ in 0..3 {
        f.script.on("lead", Gate::Open, Reply::Fail);
    }
    start(&hub, id, "Go on").await;
    until_phase(&mut window, GoalPhase::Stopped).await;
    assert_eq!(
        reason(&hub, id),
        (GoalPhase::Stopped, Some(GoalReason::Errors))
    );
    assert_eq!(f.script.requests("lead").len(), 3);
    // One notice of the end, not one per failure.
    assert_eq!(
        told(&mut notices).await,
        [Notable::GoalStopped(GoalReason::Errors)]
    );

    // Two, a good turn, two more: it goes on.
    f.script.on("lead", Gate::Open, Reply::Fail);
    f.script.on("lead", Gate::Open, Reply::Fail);
    works(&f, "better");
    f.script.on("lead", Gate::Open, Reply::Fail);
    f.script.on("lead", Gate::Open, Reply::Fail);
    f.script.calls("lead", vec![done("done")]);
    start(&hub, id, "Go on, again").await;
    until_phase(&mut window, GoalPhase::Reported).await;
    assert_eq!(goal(&hub, id).errors, 0);
}

#[tokio::test(start_paused = true)]
async fn the_quota_of_the_subscription_pauses_without_a_new_try() {
    let Setup {
        f,
        hub,
        id,
        mut window,
    } = setup("quota");
    let mut notices = hub.notices();
    f.script.on("lead", Gate::Open, Reply::Limit);
    start(&hub, id, "Go on").await;
    until_phase(&mut window, GoalPhase::Paused).await;
    assert_eq!(
        reason(&hub, id),
        (GoalPhase::Paused, Some(GoalReason::Subscription))
    );
    tokio::time::sleep(Duration::from_secs(3600)).await;
    assert_eq!(f.script.requests("lead").len(), 1, "no new try");
    assert_eq!(
        told(&mut notices).await,
        [Notable::GoalPaused(GoalReason::Subscription)]
    );
    // Only the human starts it again, and a goal paused is not another one.
    assert!(
        hub.start_goal(id, "Other".into(), 5, None, None, None)
            .await
            .is_err()
    );
    works(&f, "back");
    f.script.calls("lead", vec![done("finished")]);
    hub.resume_goal(id).await.unwrap();
    until_phase(&mut window, GoalPhase::Reported).await;
    assert_eq!(goal(&hub, id).report.as_deref(), Some("finished"));
    hub.close_goal(id).unwrap();
    assert!(hub.resume_goal(id).await.is_err(), "nothing to resume");
}

#[tokio::test(start_paused = true)]
async fn stop_ends_the_goal_and_the_turn() {
    let Setup {
        f,
        hub,
        id,
        mut window,
    } = setup("stop");
    let mut notices = hub.notices();
    let held = std::sync::Arc::new(tokio::sync::Semaphore::new(0));
    f.script
        .on("lead", Gate::Held(held.clone()), Reply::Text("slow"));
    start(&hub, id, "Go on").await;
    loop {
        if matches!(next(&mut window).await, Event::MessageStart { .. }) {
            break;
        }
    }
    hub.stop_goal(id).await.unwrap();
    let events = one_turn(&mut window).await;
    assert!(
        matches!(events.last(), Some(Event::Cancelled { .. })),
        "{events:?}"
    );
    assert_eq!(
        reason(&hub, id),
        (GoalPhase::Stopped, Some(GoalReason::Stop))
    );
    tokio::time::sleep(Duration::from_secs(600)).await;
    assert_eq!(f.script.requests("lead").len(), 1);
    // The human did it: nothing to tell.
    assert!(told(&mut notices).await.is_empty());
    assert!(hub.stop_goal(id).await.is_err());

    // The usual Stop of the turn ends the goal too.
    f.script.on("lead", Gate::Held(held), Reply::Text("slow"));
    start(&hub, id, "Go on, again").await;
    loop {
        if matches!(next(&mut window).await, Event::MessageStart { .. }) {
            break;
        }
    }
    hub.cancel(id).await.unwrap();
    one_turn(&mut window).await;
    assert_eq!(
        reason(&hub, id),
        (GoalPhase::Stopped, Some(GoalReason::Stop))
    );
}

#[tokio::test(start_paused = true)]
async fn the_time_of_the_goal_cuts_the_turn() {
    let Setup {
        f,
        hub,
        id,
        mut window,
    } = setup("time");
    let held = std::sync::Arc::new(tokio::sync::Semaphore::new(0));
    f.script.on("lead", Gate::Held(held), Reply::Text("never"));
    hub.start_goal(id, "Go on".into(), 20, None, Some(5), None)
        .await
        .unwrap();
    until_phase(&mut window, GoalPhase::Stopped).await;
    let g = goal(&hub, id);
    assert_eq!(g.reason, Some(GoalReason::Time));
    assert!(g.elapsed_ms >= 300_000, "{}", g.elapsed_ms);

    // Time already used counts for the turns that follow.
    let slow = std::sync::Arc::new(tokio::sync::Semaphore::new(0));
    let never = std::sync::Arc::new(tokio::sync::Semaphore::new(0));
    f.script.on(
        "lead",
        Gate::Held(slow.clone()),
        Reply::Calls(vec![read("a.txt")]),
    );
    f.script.text("lead", "late");
    f.script.on("lead", Gate::Held(never), Reply::Text("never"));
    hub.start_goal(id, "Again".into(), 20, None, Some(5), None)
        .await
        .unwrap();
    loop {
        if matches!(next(&mut window).await, Event::MessageStart { .. }) {
            break;
        }
    }
    tokio::time::sleep(Duration::from_secs(200)).await;
    slow.add_permits(1);
    until_phase(&mut window, GoalPhase::Stopped).await;
    let g = goal(&hub, id);
    assert_eq!((g.reason, g.turn), (Some(GoalReason::Time), 2));
    assert!(
        (300_000..302_000).contains(&g.elapsed_ms),
        "{}",
        g.elapsed_ms
    );
}

#[tokio::test(start_paused = true)]
async fn the_cap_stops_a_bot_called_on_too() {
    let Setup {
        f,
        hub,
        id,
        mut window,
    } = setup("cap");
    let mut notices = hub.notices();
    // 110 millionths per call, with these prices.
    f.script.calls("lead", vec![ask("x", "look at it")]);
    f.script.calls("x", vec![read("a.txt")]);
    f.script.text("x", "never reached");
    f.script.text("lead", "never reached either");
    hub.start_goal(id, "Go on".into(), 20, Some(0.00015), None, None)
        .await
        .unwrap();
    until_phase(&mut window, GoalPhase::Stopped).await;
    let g = goal(&hub, id);
    assert_eq!(g.reason, Some(GoalReason::Cap), "{g:?}");
    assert_eq!((g.spent_microusd, g.priced_calls), (220, 2));
    assert_eq!(
        f.script.requests("x").len(),
        1,
        "stopped before its next call"
    );
    assert_eq!(f.script.requests("lead").len(), 1);
    assert_eq!(
        told(&mut notices).await,
        [Notable::GoalStopped(GoalReason::Cap)]
    );
    // A subscription has no price: nothing counts, nothing stops.
    assert!(
        hub.conversation(id)
            .unwrap()
            .goal_state
            .unwrap()
            .cap_microusd
            == Some(150)
    );
}

#[tokio::test(start_paused = true)]
async fn the_goal_waits_for_the_answer_to_a_question() {
    let Setup {
        f,
        hub,
        id,
        mut window,
    } = setup("pause-question");
    let mut notices = hub.notices();
    f.script.calls(
        "lead",
        vec![(
            "ask_user",
            json!({"questions": [{"title": "Which?", "kind": "single", "options": ["a", "b"]}]}),
        )],
    );
    works(&f, "on it");
    f.script.calls("lead", vec![done("finished")]);
    start(&hub, id, "Go on").await;
    let events = one_turn_with_questions(&mut window).await;
    let call = events
        .iter()
        .find_map(|e| match e {
            Event::Questions { call_id, .. } => Some(call_id.clone()),
            _ => None,
        })
        .unwrap();
    tokio::time::sleep(Duration::from_secs(600)).await;
    assert_eq!(f.script.requests("lead").len(), 1, "the loop waits");
    assert_eq!(goal(&hub, id).phase, GoalPhase::Running);
    assert!(hub.conversation(id).unwrap().awaiting_answer);
    assert_eq!(told(&mut notices).await, [Notable::Questions]);
    // Another goal cannot start on top of it.
    assert!(
        hub.start_goal(id, "Other".into(), 5, None, None, None)
            .await
            .is_err()
    );

    hub.answer_questions(
        id,
        call,
        vec![Rep::Choices {
            selected: vec!["a".into()],
            other: None,
        }],
        None,
    )
    .await
    .unwrap();
    until_phase(&mut window, GoalPhase::Reported).await;
    // The answer turn and the turn after it: the loop is back.
    assert_eq!(goal(&hub, id).turn, 3);
}

async fn one_turn_with_questions(window: &mut Opened) -> Vec<Event> {
    one_turn(window).await
}

#[tokio::test(start_paused = true)]
async fn a_message_of_the_human_is_read_at_the_next_turn_and_the_loop_goes_on() {
    let Setup {
        f,
        hub,
        id,
        mut window,
    } = setup("message");
    let held = std::sync::Arc::new(tokio::sync::Semaphore::new(0));
    f.script
        .on("lead", Gate::Held(held.clone()), Reply::Text("thinking"));
    works(&f, "with tabs");
    f.script.calls("lead", vec![done("finished")]);
    start(&hub, id, "Format the files").await;
    loop {
        if matches!(next(&mut window).await, Event::MessageStart { .. }) {
            break;
        }
    }
    hub.send(id, "use tabs".into(), None).await.unwrap();
    held.add_permits(1);
    until_phase(&mut window, GoalPhase::Reported).await;
    let requests = f.script.requests("lead");
    let read_it = requests.iter().any(|r| {
        r.messages
            .iter()
            .any(|m| m.role == Role::User && m.plain_text().contains("use tabs"))
    });
    assert!(read_it, "the bot never read the message");
    assert_eq!(goal(&hub, id).phase, GoalPhase::Reported);
    assert!(goal(&hub, id).turn >= 3);
}

#[tokio::test(start_paused = true)]
async fn a_goal_is_refused_where_it_cannot_run() {
    let Setup {
        f,
        hub,
        id,
        mut window,
    } = setup("refused");
    for (objective, turns, cap, minutes) in [
        ("", 20, None, None),
        ("go", 0, None, None),
        ("go", 201, None, None),
        ("go", 20, Some(0.0), None),
        ("go", 20, Some(-1.0), None),
        ("go", 20, None, Some(4)),
        ("go", 20, None, Some(1441)),
    ] {
        let refused = hub
            .start_goal(id, objective.into(), turns, cap, minutes, None)
            .await;
        assert!(
            refused.is_err(),
            "{objective:?} {turns} {cap:?} {minutes:?}"
        );
    }
    assert!(hub.conversation(id).unwrap().goal_state.is_none());
    assert!(hub.stop_goal(id).await.is_err());
    assert!(hub.resume_goal(id).await.is_err());
    assert!(hub.close_goal(id).is_err());

    // Plan mode, and a plan to review.
    hub.set_plan(id, true).unwrap();
    assert!(
        hub.start_goal(id, "go".into(), 20, None, None, None)
            .await
            .is_err()
    );
    hub.set_plan(id, false).unwrap();
    f.store
        .change_plan_state(id, |_| {
            Ok(Some(PlanState {
                path: "/p/x.md".into(),
                version: 1,
                phase: PlanPhase::Proposed,
            }))
        })
        .unwrap();
    assert!(
        hub.start_goal(id, "go".into(), 20, None, None, None)
            .await
            .is_err()
    );
    f.store.change_plan_state(id, |_| Ok(None)).unwrap();
    assert!(hub.conversation(id).unwrap().goal_state.is_none());

    // A turn under way.
    let held = std::sync::Arc::new(tokio::sync::Semaphore::new(0));
    f.script
        .on("lead", Gate::Held(held.clone()), Reply::Text("slow"));
    hub.send(id, "hi".into(), None).await.unwrap();
    assert!(
        hub.start_goal(id, "go".into(), 20, None, None, None)
            .await
            .is_err()
    );
    held.add_permits(1);
    one_turn(&mut window).await;
    // The refusals changed nothing: it starts now.
    f.script.calls("lead", vec![done("done")]);
    start(&hub, id, "go").await;
    until_phase(&mut window, GoalPhase::Reported).await;
}

#[tokio::test(start_paused = true)]
async fn the_tool_is_for_the_bot_of_the_conversation_only() {
    let Setup {
        f,
        hub,
        id,
        mut window,
    } = setup("tool-owner");
    f.script.calls(
        "lead",
        vec![ask("x", "q"), ("subagent", json!({"task": "work"}))],
    );
    f.script.text("x", "answer");
    f.script.text("lead", "copy done");
    f.script.text("lead", "all done");
    f.script.calls("lead", vec![done("finished")]);
    start(&hub, id, "go").await;
    until_phase(&mut window, GoalPhase::Reported).await;
    for request in f.script.requests("x") {
        assert!(!tools_of(&request).contains(&"goal_done"));
    }
    let copies: Vec<Request> = f
        .script
        .requests("lead")
        .into_iter()
        .filter(|r| r.system.contains("You are a subagent"))
        .collect();
    assert!(!copies.is_empty());
    for request in &copies {
        assert!(!tools_of(request).contains(&"goal_done"));
    }
    let mine = f.script.requests("lead");
    assert!(tools_of(&mine[0]).contains(&"goal_done"));
}

#[tokio::test(start_paused = true)]
async fn a_restart_pauses_a_running_goal_and_never_resumes_it() {
    let Setup {
        f,
        hub,
        id,
        mut window,
    } = setup("restart");
    f.script.calls("lead", vec![done("done")]);
    start(&hub, id, "go").await;
    until_phase(&mut window, GoalPhase::Reported).await;
    // A goal that ran when the server stopped.
    let mut running = goal(&hub, id);
    running.phase = GoalPhase::Running;
    running.report = None;
    f.store
        .change_goal_state(id, |_| Ok(Some(running.clone())))
        .unwrap();
    // Another, already reported, stays as it is.
    let other = hub.create("lead", f.folder.to_str()).unwrap().id;
    let mut reported = running.clone();
    reported.phase = GoalPhase::Reported;
    f.store
        .change_goal_state(other, |_| Ok(Some(reported.clone())))
        .unwrap();

    // The server stops, and another starts on the same database.
    drop((window, hub));
    tokio::time::sleep(Duration::from_secs(1)).await;
    let again = Hub::new(f.team.clone());
    assert_eq!(again.pause_goals().unwrap(), [id]);
    assert_eq!(
        reason(&again, id),
        (GoalPhase::Paused, Some(GoalReason::Restart))
    );
    assert_eq!(goal(&again, other).phase, GoalPhase::Reported);
    tokio::time::sleep(Duration::from_secs(3600)).await;
    let before = f.script.requests("lead").len();
    assert_eq!(f.script.requests("lead").len(), before);

    // The human resumes, and the turn starts at once.
    let mut window = again.open(id).unwrap();
    f.script.calls("lead", vec![done("done after the restart")]);
    again.resume_goal(id).await.unwrap();
    until_phase(&mut window, GoalPhase::Reported).await;
    assert_eq!(
        goal(&again, id).report.as_deref(),
        Some("done after the restart")
    );
}

#[tokio::test(start_paused = true)]
async fn the_judge_reads_the_objective_and_never_the_nudge() {
    let f = fixture("judge", "yolo");
    let spec = "name='lead'
provider='s'
model='lead'
judge_model='jj'
policy='smart'
                tools=['read','shell']
";
    std::fs::write(f.team.global.join("bots/lead.toml"), spec).unwrap();
    let folder = f.folder.to_str().unwrap().to_owned();
    let hub = Hub::new(f.team.clone());
    let id = hub.create("lead", Some(&folder)).unwrap().id;
    let mut window = hub.open(id).unwrap();
    works(&f, "one");
    f.script
        .calls("lead", vec![("shell", json!({"command": "echo hello"}))]);
    f.script.text("lead", "two");
    f.script.calls("lead", vec![done("done")]);
    // The same model reviews the goal: two tries after the first turn.
    f.script.text("jj", "unreadable");
    f.script.text("jj", "unreadable");
    f.script
        .text("jj", r#"{"allow": true, "reason": "harmless"}"#);
    start(&hub, id, "Migrate the tests").await;
    until_phase(&mut window, GoalPhase::Reported).await;
    let mut judged = f.script.requests("jj");
    judged.retain(|r| r.messages[0].plain_text().contains("\"flagged_because\""));
    assert_eq!(judged.len(), 1, "the shell call of the second turn");
    let asked = judged[0].messages[0].plain_text();
    assert!(
        asked.contains("\"request\":\"Migrate the tests\""),
        "{asked}"
    );
    assert!(!asked.contains("Keep working"), "{asked}");
}

fn plan_of(hub: &Hub, id: i64) -> Option<PlanState> {
    hub.conversation(id).unwrap().plan_state
}

/// A plan proposed in plan mode: its first version.
async fn proposed(s: &mut Setup) {
    s.hub.set_plan(s.id, true).unwrap();
    s.f.script.calls(
        "lead",
        vec![(
            "present_plan",
            json!({"title": "Export CSV", "plan": "## Goal\nexport the table"}),
        )],
    );
    s.hub
        .send(s.id, "plan an export".into(), None)
        .await
        .unwrap();
    one_turn(&mut s.window).await;
    assert_eq!(plan_of(&s.hub, s.id).unwrap().phase, PlanPhase::Proposed);
}

#[tokio::test(start_paused = true)]
async fn a_goal_from_a_plan_approves_it_and_one_report_ends_both() {
    let mut s = setup("from-plan");
    proposed(&mut s).await;
    let path = plan_of(&s.hub, s.id).unwrap().path;
    let (f, hub, id) = (&s.f, &s.hub, s.id);
    works(f, "one");
    f.script.calls(
        "lead",
        vec![("plan_done", json!({"report": "all exported"}))],
    );
    hub.start_goal(
        id,
        "Run the approved plan: Export CSV".into(),
        TURNS,
        None,
        None,
        Some(1),
    )
    .await
    .unwrap();
    // Approved with the start, in one operation.
    assert_eq!(plan_of(hub, id).unwrap().phase, PlanPhase::Approved);
    // The overview too: no plan left to approve.
    let pulse = hub.pulses().into_iter().find(|p| p.conversation == id);
    assert_eq!(pulse.unwrap().plan, Some(PlanPhase::Approved));
    assert!(!hub.conversation(id).unwrap().plan);
    assert!(goal(hub, id).from_plan);
    until_phase(&mut s.window, GoalPhase::Reported).await;

    // `goal_done` is never offered; `plan_done` is, and the lines say so.
    let requests = f.script.requests("lead");
    for request in &requests[1..] {
        let tools = tools_of(request);
        assert!(!tools.contains(&"goal_done"), "{tools:?}");
        assert!(tools.contains(&"plan_done"), "{tools:?}");
    }
    let said = |r: &Request| {
        r.messages.iter().flat_map(|m| &m.content).any(|p| {
            matches!(p, ContentPart::Text { text } if text.starts_with("A goal is in progress:")
                && text.contains("`plan_done`") && !text.contains("`goal_done`"))
        })
    };
    assert!(said(&requests[1]));
    let lines = nudges(&history(hub, id));
    assert!(
        lines[0].contains("`plan_done`") && !lines[0].contains("`goal_done`"),
        "{lines:?}"
    );

    // The one report ends the plan and the goal.
    let g = goal(hub, id);
    assert_eq!(
        (g.phase, g.report.as_deref()),
        (GoalPhase::Reported, Some("all exported"))
    );
    assert_eq!(plan_of(hub, id).unwrap().phase, PlanPhase::Reported);
    assert_eq!(plan_of(hub, id).unwrap().path, path);

    // The human confirms once.
    hub.finish_plan(id).unwrap();
    assert!(plan_of(hub, id).is_none());
    assert_eq!(goal(hub, id).phase, GoalPhase::Done);
}

#[tokio::test(start_paused = true)]
async fn a_goal_from_a_plan_refuses_goal_done() {
    let mut s = setup("from-plan-refuse");
    proposed(&mut s).await;
    let (f, hub, id) = (&s.f, &s.hub, s.id);
    f.script.calls("lead", vec![done("sneaky")]);
    f.script.text("lead", "ok");
    f.script.text("lead", "still ok");
    hub.start_goal(id, "Run it".into(), 3, None, None, Some(1))
        .await
        .unwrap();
    let events = one_turn(&mut s.window).await;
    assert!(
        events.iter().any(|e| matches!(e, Event::ToolResult { is_error: true, content, .. } if content.contains("plan_done"))),
        "{events:?}"
    );
    assert_ne!(goal(hub, id).phase, GoalPhase::Reported);
}

#[tokio::test(start_paused = true)]
async fn nothing_is_approved_unless_the_goal_starts() {
    let mut s = setup("from-plan-cancel");
    proposed(&mut s).await;
    let (hub, id) = (&s.hub, s.id);
    // The window was cancelled: no call was made. The plan waits.
    assert_eq!(plan_of(hub, id).unwrap().phase, PlanPhase::Proposed);
    assert!(hub.conversation(id).unwrap().goal_state.is_none());
    // A stale version, or a bad limit, starts nothing and approves nothing.
    assert!(
        hub.start_goal(id, "Run it".into(), 20, None, None, Some(9))
            .await
            .is_err()
    );
    assert!(
        hub.start_goal(id, "Run it".into(), 0, None, None, Some(1))
            .await
            .is_err()
    );
    assert_eq!(plan_of(hub, id).unwrap().phase, PlanPhase::Proposed);
    assert!(hub.conversation(id).unwrap().plan);
    assert!(hub.conversation(id).unwrap().goal_state.is_none());
    // Without a plan version, a plan to review still refuses a goal.
    assert!(
        hub.start_goal(id, "Run it".into(), 20, None, None, None)
            .await
            .is_err()
    );
    // Nor can a plan be run as a goal when there is none.
    let other = setup("from-plan-none");
    assert!(
        other
            .hub
            .start_goal(other.id, "Run it".into(), 20, None, None, Some(1))
            .await
            .is_err()
    );
    assert!(
        other
            .hub
            .conversation(other.id)
            .unwrap()
            .goal_state
            .is_none()
    );
}

#[tokio::test(start_paused = true)]
async fn dropping_the_plan_stops_its_goal() {
    let mut s = setup("from-plan-drop");
    proposed(&mut s).await;
    let (f, hub, id) = (&s.f, &s.hub, s.id);
    f.script.calls(
        "lead",
        vec![(
            "ask_user",
            json!({"questions": [{"title": "Which?", "kind": "single", "options": ["a", "b"]}]}),
        )],
    );
    hub.start_goal(id, "Run it".into(), 5, None, None, Some(1))
        .await
        .unwrap();
    one_turn_with_questions(&mut s.window).await;
    assert_eq!(goal(hub, id).phase, GoalPhase::Running);
    // Plan mode again erases the plan: the goal has nothing to carry out.
    hub.set_plan(id, true).unwrap();
    assert!(plan_of(hub, id).is_none());
    assert_eq!(
        reason(hub, id),
        (GoalPhase::Stopped, Some(GoalReason::Stop))
    );
}

#[tokio::test(start_paused = true)]
async fn the_files_of_the_objective_are_read_with_it() {
    let mut s = setup("goal-files");
    let files = &s.f.team.attachments;
    let mut upload = files.upload(1000).unwrap();
    upload.write(b"a,b").unwrap();
    let file = upload.finish("table.csv").unwrap();
    s.f.script.calls("lead", vec![done("imported")]);
    let limits = veloce_core::hub::GoalLimits {
        max_turns: TURNS,
        cap_usd: None,
        max_minutes: None,
    };
    s.hub
        .start_goal_with(
            s.id,
            "Import it".into(),
            vec![file.id.clone()],
            limits,
            None,
        )
        .await
        .unwrap();
    let seen = until_phase(&mut s.window, GoalPhase::Reported).await;
    // The windows show it, and the objective is only what was typed.
    assert!(seen.iter().any(|e| matches!(e,
        Event::UserMessage { text, attachments, .. }
            if text == "Import it" && attachments.len() == 1 && attachments[0].id == file.id)));
    assert_eq!(goal(&s.hub, s.id).objective, "Import it");
    let sent = &s.f.script.requests("lead")[0].messages;
    assert!(sent[0].plain_text().contains("table.csv"), "{sent:?}");
}
