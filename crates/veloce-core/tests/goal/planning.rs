//! Plan mode turned on while a goal is under way.

use super::*;

#[tokio::test(start_paused = true)]
async fn plan_mode_pauses_the_goal_and_the_plan_can_be_approved() {
    let mut s = setup("planning");
    let held = Arc::new(Semaphore::new(0));
    s.f.script
        .on("lead", Gate::Held(held.clone()), Reply::Text("one part"));
    start(&s.hub, s.id, "Go on").await;
    while s.f.script.requests("lead").is_empty() {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    let paused = s.hub.set_plan(s.id, true).unwrap().goal_state.unwrap();
    assert_eq!(
        (paused.phase, paused.reason),
        (GoalPhase::Paused, Some(GoalReason::Plan))
    );
    // The turn under way ends, and nothing follows it.
    held.add_permits(1);
    one_turn(&mut s.window).await;
    tokio::time::sleep(Duration::from_secs(600)).await;
    assert_eq!(s.f.script.requests("lead").len(), 1);

    // A message is an ordinary turn: the plan is proposed, then approved.
    proposed(&mut s).await;
    let plan = plan_of(&s.hub, s.id).unwrap();
    s.f.script.text("lead", "carried out");
    s.hub.approve_plan(s.id, plan.version).await.unwrap();
    one_turn(&mut s.window).await;
    tokio::time::sleep(Duration::from_secs(600)).await;
    assert_eq!(goal(&s.hub, s.id).phase, GoalPhase::Paused);

    // The human resumes it.
    s.f.script.calls("lead", vec![done("finished")]);
    s.hub.resume_goal(s.id).await.unwrap();
    until_phase(&mut s.window, GoalPhase::Reported).await;
}

/// The goal was stopped before: dropping its plan leaves alone the turn of the
/// human that runs since.
#[tokio::test(start_paused = true)]
async fn dropping_the_plan_of_a_stopped_goal_does_not_cut_a_turn() {
    let mut s = setup("planning-stopped");
    proposed(&mut s).await;
    let plan = plan_of(&s.hub, s.id).unwrap();
    let held = Arc::new(Semaphore::new(0));
    s.f.script
        .on("lead", Gate::Held(held.clone()), Reply::Text("never said"));
    s.hub
        .start_goal(s.id, "Run it".into(), TURNS, None, None, Some(plan.version))
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_secs(1)).await;
    s.hub.stop_goal(s.id).await.unwrap();
    one_turn(&mut s.window).await;
    assert_eq!(reason(&s.hub, s.id).0, GoalPhase::Stopped);

    s.f.script
        .on("lead", Gate::Held(held.clone()), Reply::Text("the answer"));
    s.hub.send(s.id, "a question".into(), None).await.unwrap();
    tokio::time::sleep(Duration::from_secs(1)).await;
    s.hub.set_plan(s.id, true).unwrap();
    assert_eq!(plan_of(&s.hub, s.id), None);
    tokio::time::sleep(Duration::from_secs(1)).await;
    held.add_permits(2);
    let seen = one_turn(&mut s.window).await;
    assert!(
        matches!(seen.last(), Some(Event::MessageEnd { .. })),
        "{seen:?}"
    );
}
