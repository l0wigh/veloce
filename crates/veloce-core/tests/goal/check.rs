//! The reviewer that says whether the goal is reached.

use super::*;

const DONE: &str = r#"{"verdict": "done", "reason": "Everything is there"}"#;
const MORE: &str = r#"{"verdict": "continue", "reason": "The tests were not run."}"#;
const WAIT: &str = r#"{"verdict": "wait", "reason": "The key is Thomas's to give"}"#;

fn asked_of_the_reviewer(f: &Fixture) -> Vec<String> {
    let requests = f.script.requests("checker");
    requests
        .iter()
        .map(|r| r.messages[0].plain_text())
        .collect()
}

#[tokio::test(start_paused = true)]
async fn a_goal_reached_ends_without_one_more_turn() {
    let mut s = setup("check-done");
    let (f, hub, id) = (&s.f, &s.hub, s.id);
    let mut notices = hub.notices();
    works(f, "it is moved");
    f.script.text("checker", DONE);
    start(hub, id, "Move the file").await;
    until_phase(&mut s.window, GoalPhase::Reported).await;
    let g = goal(hub, id);
    assert_eq!((g.turn, g.report), (1, None));
    assert_eq!(g.note.as_deref(), Some("Everything is there"));
    assert_eq!(told(&mut notices).await, [Notable::GoalReported]);
    assert_eq!(f.script.requests("lead").len(), 2);
    let asked = asked_of_the_reviewer(f);
    assert_eq!(asked.len(), 1);
    assert!(asked[0].contains("Move the file") && asked[0].contains("it is moved"));
    assert!(asked[0].contains("a.txt"), "{}", asked[0]);
    // Confirmed as after a report.
    hub.close_goal(id).unwrap();
    assert_eq!(goal(hub, id).phase, GoalPhase::Done);
}

#[tokio::test(start_paused = true)]
async fn what_is_missing_is_said_to_the_bot() {
    let mut s = setup("check-more");
    let (f, hub, id) = (&s.f, &s.hub, s.id);
    works(f, "one");
    f.script.text("checker", MORE);
    works(f, "two");
    f.script.text("checker", DONE);
    start(hub, id, "Move the file").await;
    until_phase(&mut s.window, GoalPhase::Reported).await;
    let messages = history(hub, id);
    let lines = nudges(&messages);
    assert_eq!(lines.len(), 1);
    assert!(
        lines[0].contains("A reviewer says what is missing: The tests were not run."),
        "{lines:?}"
    );
    let reasons: Vec<_> = messages
        .iter()
        .flat_map(|m| &m.content)
        .filter_map(|p| match p {
            ContentPart::GoalNudge(n) => n.reason.as_deref(),
            _ => None,
        })
        .collect();
    assert_eq!(reasons, ["The tests were not run."]);
    assert_eq!(goal(hub, id).turn, 2);
}

#[tokio::test(start_paused = true)]
async fn a_bot_that_waits_for_the_human_is_paused_until_a_message() {
    let mut s = setup("check-wait");
    let (f, hub, id) = (&s.f, &s.hub, s.id);
    let mut notices = hub.notices();
    // Without a tool call, and it is no lack of progress.
    f.script.text("lead", "I need the key");
    f.script.text("checker", WAIT);
    start(hub, id, "Publish it").await;
    until_phase(&mut s.window, GoalPhase::Paused).await;
    assert_eq!(
        reason(hub, id),
        (GoalPhase::Paused, Some(GoalReason::Waiting))
    );
    assert_eq!(
        goal(hub, id).note.as_deref(),
        Some("The key is Thomas's to give")
    );
    assert_eq!(
        told(&mut notices).await,
        [Notable::GoalPaused(GoalReason::Waiting)]
    );
    assert_eq!(f.script.requests("lead").len(), 1, "nothing runs meanwhile");
    works(f, "published");
    f.script.text("checker", DONE);
    hub.send(id, "here it is".into(), None).await.unwrap();
    until_phase(&mut s.window, GoalPhase::Reported).await;
    assert_eq!(goal(hub, id).turn, 2);
}

#[tokio::test(start_paused = true)]
async fn a_limit_goes_before_waiting_but_not_before_the_end() {
    for (answer, phase, why) in [
        (WAIT, GoalPhase::Stopped, Some(GoalReason::Turns)),
        (MORE, GoalPhase::Stopped, Some(GoalReason::Turns)),
        (DONE, GoalPhase::Reported, None),
    ] {
        let mut s = setup("check-limit");
        works(&s.f, "one");
        s.f.script.text("checker", answer);
        s.hub
            .start_goal(s.id, "Move it".into(), 1, None, None, None)
            .await
            .unwrap();
        until_phase(&mut s.window, phase).await;
        assert_eq!(reason(&s.hub, s.id), (phase, why));
    }
}

#[tokio::test(start_paused = true)]
async fn a_report_refused_goes_on_in_the_same_turn() {
    let mut s = setup("check-refused");
    let (f, hub, id) = (&s.f, &s.hub, s.id);
    f.script.calls("lead", vec![done("moved")]);
    f.script.text("checker", MORE);
    f.script.calls("lead", vec![done("moved and tested")]);
    f.script.text("checker", DONE);
    start(hub, id, "Move the file").await;
    until_phase(&mut s.window, GoalPhase::Reported).await;
    let g = goal(hub, id);
    assert_eq!((g.turn, g.report.as_deref()), (1, Some("moved and tested")));
    let results = results(&history(hub, id));
    assert_eq!(
        results[0],
        (
            "Not accepted yet: The tests were not run. Keep working, then report again.".into(),
            true
        )
    );
    assert!(!results[1].1);
    let asked = asked_of_the_reviewer(f);
    assert!(asked[0].contains("moved") && asked[1].contains("moved and tested"));
}

#[tokio::test(start_paused = true)]
async fn a_report_is_accepted_after_two_refusals() {
    let mut s = setup("check-twice");
    let (f, hub, id) = (&s.f, &s.hub, s.id);
    for _ in 0..3 {
        f.script.calls("lead", vec![done("moved")]);
        f.script.text("checker", MORE);
    }
    start(hub, id, "Move the file").await;
    until_phase(&mut s.window, GoalPhase::Reported).await;
    let g = goal(hub, id);
    assert_eq!((g.turn, g.report.as_deref()), (1, Some("moved")));
    // The human reads what the reviewer still said.
    assert_eq!(g.note.as_deref(), Some("The tests were not run."));
    assert_eq!(f.script.requests("checker").len(), 2);
}

#[tokio::test(start_paused = true)]
async fn the_report_of_a_plan_is_reviewed_with_the_plan() {
    let mut s = setup("check-plan");
    proposed(&mut s).await;
    let (f, hub, id) = (&s.f, &s.hub, s.id);
    let report = || ("plan_done", json!({"report": "exported"}));
    f.script.calls("lead", vec![report()]);
    f.script.text("checker", MORE);
    f.script.calls("lead", vec![read("a.txt"), report()]);
    f.script.text("checker", DONE);
    hub.start_goal(id, "Run the plan".into(), TURNS, None, None, Some(1))
        .await
        .unwrap();
    let seen = until_phase(&mut s.window, GoalPhase::Reported).await;
    let plans = seen
        .iter()
        .filter(|e| matches!(e, Event::Plan { plan: Some(p) } if p.phase == PlanPhase::Reported));
    assert_eq!(plans.count(), 1, "nothing shown for the refused one");
    assert_eq!(plan_of(hub, id).unwrap().phase, PlanPhase::Reported);
    assert_eq!(goal(hub, id).turn, 1);
    let asked = asked_of_the_reviewer(f);
    assert!(asked[0].contains("export the table"), "{}", asked[0]);
}

#[tokio::test(start_paused = true)]
async fn a_plan_the_reviewer_found_done_is_closed_with_its_goal() {
    let mut s = setup("check-plan-done");
    proposed(&mut s).await;
    let (f, hub, id) = (&s.f, &s.hub, s.id);
    works(f, "exported");
    f.script.text("checker", DONE);
    hub.start_goal(id, "Run the plan".into(), TURNS, None, None, Some(1))
        .await
        .unwrap();
    until_phase(&mut s.window, GoalPhase::Reported).await;
    assert_eq!(plan_of(hub, id).unwrap().phase, PlanPhase::Approved);
    hub.close_goal(id).unwrap();
    assert!(plan_of(hub, id).is_none());
}

#[tokio::test(start_paused = true)]
async fn without_a_usable_answer_all_is_as_before() {
    let mut s = setup("check-broken");
    let (f, hub, id) = (&s.f, &s.hub, s.id);
    works(f, "one");
    f.script.on("checker", Gate::Open, Reply::Fail);
    f.script.calls("lead", vec![done("moved")]);
    f.script.on("checker", Gate::Open, Reply::Fail);
    start(hub, id, "Move the file").await;
    until_phase(&mut s.window, GoalPhase::Reported).await;
    let g = goal(hub, id);
    assert_eq!((g.turn, g.report.as_deref()), (2, Some("moved")));
    assert_eq!(g.note, None);
    assert_eq!(g.errors, 0);
    assert!(!nudges(&history(hub, id))[0].contains("reviewer"));
}

#[tokio::test(start_paused = true)]
async fn stop_works_while_the_reviewer_reads() {
    let mut s = setup("check-stop");
    let (f, hub, id) = (&s.f, &s.hub, s.id);
    works(f, "one");
    let held = std::sync::Arc::new(tokio::sync::Semaphore::new(0));
    f.script
        .on("checker", Gate::Held(held.clone()), Reply::Text(DONE));
    start(hub, id, "Move the file").await;
    while f.script.requests("checker").is_empty() {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    hub.stop_goal(id).await.unwrap();
    one_turn(&mut s.window).await;
    held.add_permits(1);
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_eq!(
        reason(hub, id),
        (GoalPhase::Stopped, Some(GoalReason::Stop))
    );
    assert_eq!(f.script.requests("lead").len(), 2);
}

#[tokio::test(start_paused = true)]
async fn the_reviewer_counts_in_the_cap() {
    let mut s = setup("check-cap");
    let (f, hub, id) = (&s.f, &s.hub, s.id);
    // 110 millionths per call: two of the bot, then the reviewer's.
    works(f, "one");
    f.script.text("checker", MORE);
    hub.start_goal(id, "Go on".into(), 20, Some(0.0003), None, None)
        .await
        .unwrap();
    until_phase(&mut s.window, GoalPhase::Stopped).await;
    let g = goal(hub, id);
    assert_eq!(g.reason, Some(GoalReason::Cap));
    assert_eq!((g.spent_microusd, g.priced_calls), (330, 3));
    assert_eq!(f.script.requests("lead").len(), 2);
}

#[tokio::test(start_paused = true)]
async fn the_reviewer_is_not_asked_when_the_human_is() {
    let mut s = setup("check-asked");
    let (f, hub, id) = (&s.f, &s.hub, s.id);
    f.script.calls(
        "lead",
        vec![(
            "ask_user",
            json!({"questions": [{"title": "Which one?", "kind": "text"}]}),
        )],
    );
    start(hub, id, "Move the file").await;
    one_turn(&mut s.window).await;
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert!(f.script.requests("checker").is_empty());
    assert_eq!(goal(hub, id).phase, GoalPhase::Running);
}

#[tokio::test(start_paused = true)]
async fn a_message_that_waits_goes_before_the_reviewer() {
    let mut s = setup("check-message");
    let (f, hub, id) = (&s.f, &s.hub, s.id);
    let held = std::sync::Arc::new(tokio::sync::Semaphore::new(0));
    f.script.on(
        "lead",
        Gate::Open,
        Reply::Halves("half ", "done", held.clone()),
    );
    works(f, "read");
    f.script.text("checker", DONE);
    start(hub, id, "Move the file").await;
    while f.script.requests("lead").is_empty() {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    hub.send(id, "and the other one".into(), None)
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(10)).await;
    held.add_permits(1);
    until_phase(&mut s.window, GoalPhase::Reported).await;
    let asked = asked_of_the_reviewer(f);
    assert_eq!(asked.len(), 1);
    assert!(asked[0].contains("and the other one"), "{}", asked[0]);
}

#[tokio::test(start_paused = true)]
async fn a_message_sent_while_the_reviewer_says_wait_starts_the_goal_again() {
    let mut s = setup("check-race");
    let (f, hub, id) = (&s.f, &s.hub, s.id);
    f.script.text("lead", "I need the key");
    let held = std::sync::Arc::new(tokio::sync::Semaphore::new(0));
    f.script
        .on("checker", Gate::Held(held.clone()), Reply::Text(WAIT));
    works(f, "published");
    f.script.text("checker", DONE);
    start(hub, id, "Publish it").await;
    while f.script.requests("checker").is_empty() {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    hub.send(id, "here it is".into(), None).await.unwrap();
    tokio::time::sleep(Duration::from_millis(10)).await;
    held.add_permits(1);
    until_phase(&mut s.window, GoalPhase::Reported).await;
    assert_eq!(goal(hub, id).turn, 2);
}

#[tokio::test(start_paused = true)]
async fn a_goal_that_replaces_a_reported_one_ends_its_plan() {
    let mut s = setup("check-replaced");
    proposed(&mut s).await;
    let (f, hub, id) = (&s.f, &s.hub, s.id);
    works(f, "exported");
    f.script.text("checker", DONE);
    hub.start_goal(id, "Run the plan".into(), TURNS, None, None, Some(1))
        .await
        .unwrap();
    until_phase(&mut s.window, GoalPhase::Reported).await;
    works(f, "moved");
    f.script.text("checker", DONE);
    start(hub, id, "Move the file").await;
    until_phase(&mut s.window, GoalPhase::Reported).await;
    assert!(plan_of(hub, id).is_none());
    assert!(!goal(hub, id).from_plan);
}

#[tokio::test(start_paused = true)]
async fn a_message_in_plan_mode_leaves_the_goal_paused() {
    let mut s = setup("check-planning");
    s.f.script.text("lead", "I need the key");
    s.f.script.text("checker", WAIT);
    start(&s.hub, s.id, "Publish it").await;
    until_phase(&mut s.window, GoalPhase::Paused).await;
    proposed(&mut s).await;
    tokio::time::sleep(Duration::from_secs(60)).await;
    assert_eq!(
        reason(&s.hub, s.id),
        (GoalPhase::Paused, Some(GoalReason::Waiting))
    );
    assert_eq!(s.f.script.requests("lead").len(), 2);
}
