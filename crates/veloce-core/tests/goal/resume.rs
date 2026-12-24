//! A goal that starts again: resumed, continued or replaced.

use super::*;

/// Changes the goal kept in the database, as a turn would have left it.
fn set(s: &Setup, change: impl FnOnce(&mut GoalState)) -> GoalState {
    let kept = s.f.store.change_goal_state(s.id, |state| {
        let mut goal = state.expect("no goal");
        change(&mut goal);
        Ok(Some(goal))
    });
    kept.unwrap().unwrap()
}

/// A goal reported on its first turn.
async fn reported(name: &str) -> Setup {
    let mut s = setup(name);
    s.f.script.calls("lead", vec![done("done")]);
    start(&s.hub, s.id, "Go on").await;
    until_phase(&mut s.window, GoalPhase::Reported).await;
    s
}

/// A goal that carries out an approved plan, reported with it.
async fn plan_reported(name: &str) -> Setup {
    let mut s = setup(name);
    proposed(&mut s).await;
    plan_done(&s, "exported");
    s.hub
        .start_goal(s.id, "Run it".into(), TURNS, None, None, Some(1))
        .await
        .unwrap();
    until_phase(&mut s.window, GoalPhase::Reported).await;
    s
}

fn plan_done(s: &Setup, report: &str) {
    let call = ("plan_done", json!({"report": report}));
    s.f.script.calls("lead", vec![call]);
}

fn plan_phase(s: &Setup) -> Option<PlanPhase> {
    plan_of(&s.hub, s.id).map(|p| p.phase)
}

/// The refusal, which must leave the goal and the plan as they were.
async fn refused(s: &Setup) -> String {
    let before = (goal(&s.hub, s.id), plan_of(&s.hub, s.id));
    let requests = s.f.script.requests("lead").len();
    let error = s.hub.resume_goal(s.id).await.expect_err("resumed");
    tokio::time::sleep(Duration::from_secs(60)).await;
    assert_eq!((goal(&s.hub, s.id), plan_of(&s.hub, s.id)), before);
    assert_eq!(s.f.script.requests("lead").len(), requests);
    error.to_string()
}

#[tokio::test(start_paused = true)]
async fn a_goal_stopped_by_the_human_resumes() {
    let mut s = setup("resume-stop");
    let held = std::sync::Arc::new(tokio::sync::Semaphore::new(0));
    s.f.script
        .on("lead", Gate::Held(held), Reply::Text("never"));
    start(&s.hub, s.id, "Go on").await;
    while !matches!(next(&mut s.window).await, Event::MessageStart { .. }) {}
    // Not while it runs.
    assert!(s.hub.resume_goal(s.id).await.is_err());
    set(&s, |g| g.waiting = true);
    s.hub.stop_goal(s.id).await.unwrap();
    assert!(!goal(&s.hub, s.id).waiting);
    one_turn(&mut s.window).await;

    set(&s, |g| {
        (g.errors, g.idle_turns, g.waiting) = (2, 1, true);
        g.note = Some("the tests are missing".into());
    });
    s.f.script.calls("lead", vec![done("finished")]);
    let g = s.hub.resume_goal(s.id).await.unwrap().goal_state.unwrap();
    assert_eq!((g.phase, g.reason), (GoalPhase::Running, None));
    assert_eq!((g.errors, g.idle_turns, g.waiting), (0, 0, false));
    assert_eq!((g.note, g.max_turns), (None, TURNS));
    // Once: the second window finds it running.
    assert!(s.hub.resume_goal(s.id).await.is_err());
    until_phase(&mut s.window, GoalPhase::Reported).await;
    assert_eq!(goal(&s.hub, s.id).turn, 2);
}

#[tokio::test(start_paused = true)]
async fn a_goal_out_of_turns_resumes_with_more() {
    let mut s = setup("resume-turns");
    works(&s.f, "one");
    s.hub
        .start_goal(s.id, "Go on".into(), 1, None, None, None)
        .await
        .unwrap();
    until_phase(&mut s.window, GoalPhase::Stopped).await;
    assert_eq!(goal(&s.hub, s.id).reason, Some(GoalReason::Turns));
    works(&s.f, "two");
    s.f.script.calls("lead", vec![done("finished")]);
    s.hub.resume_goal(s.id).await.unwrap();
    until_phase(&mut s.window, GoalPhase::Reported).await;
    let g = goal(&s.hub, s.id);
    assert_eq!((g.turn, g.max_turns), (3, 21));
}

#[tokio::test(start_paused = true)]
async fn a_goal_out_of_time_resumes_with_an_hour_more() {
    let mut s = setup("resume-time");
    let held = std::sync::Arc::new(tokio::sync::Semaphore::new(0));
    s.f.script
        .on("lead", Gate::Held(held), Reply::Text("never"));
    s.hub
        .start_goal(s.id, "Go on".into(), TURNS, None, Some(5), None)
        .await
        .unwrap();
    until_phase(&mut s.window, GoalPhase::Stopped).await;
    assert_eq!(goal(&s.hub, s.id).reason, Some(GoalReason::Time));
    // Part of a minute counts for a whole one.
    set(&s, |g| g.elapsed_ms = 5 * 60_000 + 1);
    works(&s.f, "two");
    s.f.script.calls("lead", vec![done("finished")]);
    s.hub.resume_goal(s.id).await.unwrap();
    until_phase(&mut s.window, GoalPhase::Reported).await;
    let g = goal(&s.hub, s.id);
    assert_eq!((g.max_minutes, g.max_turns), (Some(6 + 60), TURNS));
}

#[tokio::test(start_paused = true)]
async fn a_goal_at_its_cap_does_not_resume() {
    let mut s = setup("resume-cap");
    works(&s.f, "one");
    s.hub
        .start_goal(s.id, "Go on".into(), TURNS, Some(0.00015), None, None)
        .await
        .unwrap();
    until_phase(&mut s.window, GoalPhase::Stopped).await;
    assert_eq!(goal(&s.hub, s.id).reason, Some(GoalReason::Cap));
    let error = refused(&s).await;
    assert!(error.contains("cap"), "{error}");
    // A new goal, with a new cap, is the way on.
    s.f.script.calls("lead", vec![done("finished")]);
    s.hub
        .start_goal(s.id, "Go on".into(), TURNS, Some(1.0), None, None)
        .await
        .unwrap();
    until_phase(&mut s.window, GoalPhase::Reported).await;
}

#[tokio::test(start_paused = true)]
async fn a_new_goal_replaces_a_reported_one() {
    let mut s = reported("replace").await;
    s.f.script.calls("lead", vec![done("the other too")]);
    start(&s.hub, s.id, "Another").await;
    until_phase(&mut s.window, GoalPhase::Reported).await;
    let g = goal(&s.hub, s.id);
    assert_eq!((g.objective.as_str(), g.turn), ("Another", 1));
    assert_eq!(g.report.as_deref(), Some("the other too"));
}

#[tokio::test(start_paused = true)]
async fn a_message_starts_again_a_goal_that_waits_for_the_human() {
    let mut s = reported("waiting").await;
    let paused = |reason| {
        move |g: &mut GoalState| {
            (g.phase, g.reason, g.report) = (GoalPhase::Paused, Some(reason), None);
            (g.errors, g.idle_turns, g.waiting) = (2, 1, true);
        }
    };
    // Paused for another reason, only the human's button resumes.
    let restart = set(&s, paused(GoalReason::Restart));
    s.f.script.text("lead", "hello");
    s.hub.send(s.id, "hi".into(), None).await.unwrap();
    one_turn(&mut s.window).await;
    assert_eq!(goal(&s.hub, s.id), restart);
    // At the cap no call could start: the message is an ordinary one.
    set(&s, paused(GoalReason::Waiting));
    set(&s, |g| g.cap_microusd = Some(1));
    s.f.script.text("lead", "hello again");
    s.hub.send(s.id, "hi".into(), None).await.unwrap();
    let events = one_turn(&mut s.window).await;
    assert!(matches!(events.last(), Some(Event::MessageEnd { .. })));
    assert_eq!(goal(&s.hub, s.id).phase, GoalPhase::Paused);

    // Its last turn was used: the message gives it more.
    set(&s, |g| (g.cap_microusd, g.max_turns) = (None, 1));
    works(&s.f, "thank you");
    s.f.script.calls("lead", vec![done("finished")]);
    s.hub.send(s.id, "you may".into(), None).await.unwrap();
    let g = goal(&s.hub, s.id);
    assert_eq!((g.phase, g.reason), (GoalPhase::Running, None));
    assert_eq!((g.errors, g.idle_turns, g.waiting), (0, 0, false));
    until_phase(&mut s.window, GoalPhase::Reported).await;
    let g = goal(&s.hub, s.id);
    assert_eq!((g.turn, g.max_turns), (3, 1 + TURNS));
}

#[tokio::test(start_paused = true)]
async fn the_plan_goes_back_under_way_with_its_goal() {
    let mut s = plan_reported("resume-plan").await;
    assert_eq!(plan_phase(&s), Some(PlanPhase::Reported));
    works(&s.f, "more");
    plan_done(&s, "all exported");
    s.hub.resume_goal(s.id).await.unwrap();
    assert_eq!(plan_phase(&s), Some(PlanPhase::Approved));
    let events = until_phase(&mut s.window, GoalPhase::Reported).await;
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Event::Plan { plan: Some(p) } if p.phase == PlanPhase::Approved)),
        "{events:?}"
    );
    assert_eq!(plan_phase(&s), Some(PlanPhase::Reported));
    assert_eq!(goal(&s.hub, s.id).report.as_deref(), Some("all exported"));

    // A goal that cannot resume leaves its plan reported.
    set(&s, |g| g.cap_microusd = Some(1));
    refused(&s).await;
    assert_eq!(plan_phase(&s), Some(PlanPhase::Reported));
}

#[tokio::test(start_paused = true)]
async fn a_goal_without_its_plan_does_not_resume() {
    let s = plan_reported("resume-no-plan").await;
    s.f.store.change_plan_state(s.id, |_| Ok(None)).unwrap();
    let error = refused(&s).await;
    assert!(error.contains("plan"), "{error}");
}

#[tokio::test(start_paused = true)]
async fn a_goal_does_not_resume_in_plan_mode_or_with_a_plan_to_review() {
    let mut s = reported("resume-plan-mode").await;
    proposed(&mut s).await;
    refused(&s).await;
    s.hub.set_plan(s.id, false).unwrap();
    assert_eq!(plan_phase(&s), Some(PlanPhase::Proposed));
    refused(&s).await;
}

#[tokio::test(start_paused = true)]
async fn a_message_after_the_report_of_a_plan_leaves_one_end_to_confirm() {
    let mut s = plan_reported("plan-message").await;
    s.f.script.text("lead", "you are welcome");
    s.hub.send(s.id, "thanks".into(), None).await.unwrap();
    one_turn(&mut s.window).await;
    assert_eq!(goal(&s.hub, s.id).phase, GoalPhase::Reported);
    assert_eq!(plan_phase(&s), Some(PlanPhase::Approved));
    // The plan is under way again without a report: it closes all the same.
    s.hub.close_goal(s.id).unwrap();
    assert_eq!(goal(&s.hub, s.id).phase, GoalPhase::Done);
    assert_eq!(plan_phase(&s), None);
}

#[tokio::test(start_paused = true)]
async fn a_goal_resumed_over_a_question_does_not_wait_for_the_answer() {
    let mut s = setup("resume-question");
    let question =
        json!({"questions": [{"title": "Which?", "kind": "single", "options": ["a", "b"]}]});
    s.f.script.calls("lead", vec![("ask_user", question)]);
    start(&s.hub, s.id, "Go on").await;
    one_turn(&mut s.window).await;
    assert!(s.hub.conversation(s.id).unwrap().awaiting_answer);
    s.hub.stop_goal(s.id).await.unwrap();
    s.f.script.calls("lead", vec![done("finished")]);
    let resumed = s.hub.resume_goal(s.id).await.unwrap();
    assert_eq!(resumed.state, Some(ConversationState::Running));
    until_phase(&mut s.window, GoalPhase::Reported).await;
    assert!(!s.hub.conversation(s.id).unwrap().awaiting_answer);
}

#[tokio::test(start_paused = true)]
async fn a_restart_ends_the_wait_for_background_work() {
    let s = reported("restart-waiting").await;
    set(&s, |g| (g.phase, g.waiting) = (GoalPhase::Running, true));
    assert_eq!(s.hub.pause_goals().unwrap(), [s.id]);
    let g = goal(&s.hub, s.id);
    assert_eq!((g.phase, g.waiting), (GoalPhase::Paused, false));
}

#[test]
fn a_goal_kept_by_an_older_version_is_read() {
    let old = json!({
        "objective": "Move the tests", "phase": "reported", "turn": 3, "max_turns": 20,
        "spent_microusd": 0, "started_ms": 1, "elapsed_ms": 2, "report": "done",
    });
    let read: GoalState = serde_json::from_value(old).unwrap();
    assert_eq!((read.note, read.waiting), (None, false));
    let line: veloce_proto::Nudge =
        serde_json::from_value(json!({"turn": 2, "max_turns": 20, "text": "Keep working"}))
            .unwrap();
    assert_eq!(line.reason, None);
}
