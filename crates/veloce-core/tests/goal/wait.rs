//! A goal whose bot waits for background work.

use super::*;

struct Waiting {
    f: Fixture,
    hub: Arc<Hub>,
    id: i64,
    window: Opened,
}

/// A server that keeps the registry of tickets, as `veloce serve` does.
fn served(name: &str) -> Waiting {
    let mut f = fixture(name, "yolo");
    lead(&f, "");
    f.team.tasks = Some(Arc::new(TaskStore::open(f.store.clone()).unwrap()));
    let hub = Arc::new(Hub::new(f.team.clone()));
    let id = hub.create("lead", f.folder.to_str()).unwrap().id;
    let window = hub.open(id).unwrap();
    Waiting { f, hub, id, window }
}

impl Waiting {
    /// Leaves nothing behind: some tests make many of these.
    fn clean(self) {
        let _ = std::fs::remove_dir_all(self.f.folder.parent().unwrap());
    }
}

/// An `ask` that does not wait for the bot called.
fn later(bot: &str) -> (&'static str, Value) {
    (
        "ask",
        json!({"bot": bot, "question": "a question", "wait": false}),
    )
}

/// `bot` answers `text` once the test says so.
fn holds(f: &Fixture, bot: &'static str, text: &'static str) -> Arc<Semaphore> {
    let held = Arc::new(Semaphore::new(0));
    f.script
        .on(bot, Gate::Held(held.clone()), Reply::Text(text));
    held
}

/// A turn that asks these bots and ends without their answers.
fn asks(f: &Fixture, bots: &[&str]) {
    f.script
        .calls("lead", bots.iter().map(|b| later(b)).collect());
    f.script.text("lead", "I am waiting");
}

/// Long enough for anything that may start to have started.
async fn quiet() {
    tokio::time::sleep(Duration::from_secs(600)).await;
}

/// How many times the last request of `lead` holds the answer `text`.
fn answers(f: &Fixture, text: &str) -> usize {
    let last = f.script.requests("lead").pop().unwrap();
    last.messages
        .iter()
        .flat_map(|m| &m.content)
        .filter(|p| matches!(p, ContentPart::Answer { content, .. } if content == text))
        .count()
}

/// A goal started, whose first turn asked `x` and ended.
async fn waiting(name: &str) -> (Waiting, Arc<Semaphore>) {
    let mut s = served(name);
    asks(&s.f, &["x"]);
    let held = holds(&s.f, "x", "found");
    start(&s.hub, s.id, "Go on").await;
    one_turn(&mut s.window).await;
    quiet().await;
    let g = goal(&s.hub, s.id);
    assert_eq!((g.phase, g.waiting), (GoalPhase::Running, true));
    assert_eq!(s.f.script.requests("lead").len(), 2);
    (s, held)
}

#[tokio::test(start_paused = true)]
async fn the_loop_waits_for_the_answer_and_starts_once() {
    let (mut s, held) = waiting("wait-answer").await;
    let mut notices = s.hub.notices();
    assert_eq!(goal(&s.hub, s.id).idle_turns, 0);
    // As for a ticket without a goal, the conversation is idle: the server
    // may be updated.
    assert_eq!(
        s.hub.conversation(s.id).unwrap().state,
        Some(ConversationState::Idle)
    );
    assert!(s.hub.close().is_ok());

    s.f.script.calls("lead", vec![done("finished")]);
    held.add_permits(1);
    let events = until_phase(&mut s.window, GoalPhase::Reported).await;
    let started = events.iter().filter(|e| matches!(e, Event::Nudged { .. }));
    assert_eq!(started.count(), 1, "{events:?}");
    assert_eq!(answers(&s.f, "found"), 1);
    let g = goal(&s.hub, s.id);
    assert_eq!((g.turn, g.waiting), (2, false));
    quiet().await;
    assert_eq!(s.f.script.requests("lead").len(), 3);
    assert_eq!(told(&mut notices).await, [Notable::GoalReported]);
}

#[tokio::test(start_paused = true)]
async fn each_answer_starts_a_turn_and_the_loop_waits_for_the_rest() {
    let mut s = served("wait-two");
    asks(&s.f, &["x", "y"]);
    let (x, y) = (holds(&s.f, "x", "from x"), holds(&s.f, "y", "from y"));
    start(&s.hub, s.id, "Go on").await;
    one_turn(&mut s.window).await;
    // Turns without a tool call: waiting is not a lack of progress.
    s.f.script.text("lead", "one is missing");
    x.add_permits(1);
    one_turn(&mut s.window).await;
    quiet().await;
    assert_eq!(s.f.script.requests("lead").len(), 3);
    assert_eq!((answers(&s.f, "from x"), answers(&s.f, "from y")), (1, 0));
    assert!(goal(&s.hub, s.id).waiting);

    s.f.script.calls("lead", vec![done("finished")]);
    y.add_permits(1);
    until_phase(&mut s.window, GoalPhase::Reported).await;
    assert_eq!((answers(&s.f, "from x"), answers(&s.f, "from y")), (1, 1));
    assert_eq!(goal(&s.hub, s.id).turn, 3);
}

/// Releases the end of the turn and the answer some steps of the runtime
/// apart, one way then the other, so that the answer falls at every point of
/// the end of the turn.
#[tokio::test(start_paused = true)]
async fn an_answer_at_the_very_end_of_the_turn_is_never_missed() {
    let (mut before, mut after) = (0, 0);
    for apart in -40i32..=40 {
        let mut s = served(&format!("wait-end-{apart}"));
        s.f.script.calls("lead", vec![later("x")]);
        let end = holds(&s.f, "lead", "I am waiting");
        let answer = holds(&s.f, "x", "found");
        s.f.script.calls("lead", vec![done("finished")]);
        start(&s.hub, s.id, "Go on").await;
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(s.f.script.requests("lead").len(), 2);
        assert_eq!(s.f.script.requests("x").len(), 1);

        let (first, second) = if apart < 0 {
            (&answer, &end)
        } else {
            (&end, &answer)
        };
        first.add_permits(1);
        for _ in 0..apart.abs() {
            tokio::task::yield_now().await;
        }
        second.add_permits(1);
        let events = until_phase(&mut s.window, GoalPhase::Reported).await;
        let waited = events
            .iter()
            .any(|e| matches!(e, Event::Goal { goal: Some(g) } if g.waiting));
        if waited {
            after += 1;
        } else {
            before += 1;
        }
        quiet().await;
        assert_eq!(s.f.script.requests("lead").len(), 3, "{apart}");
        assert_eq!(answers(&s.f, "found"), 1, "{apart}");
        assert_eq!(goal(&s.hub, s.id).turn, 2, "{apart}");
        s.clean();
    }
    // Both sides of the decision were met.
    assert!(before > 0 && after > 0, "{before} before, {after} after");
}

/// The same with threads and the real clock.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_and_the_end_of_the_turn_at_once() {
    for round in 0..30 {
        let mut s = served(&format!("wait-threads-{round}"));
        s.f.script.calls("lead", vec![later("x")]);
        let end = holds(&s.f, "lead", "I am waiting");
        let answer = holds(&s.f, "x", "found");
        s.f.script.calls("lead", vec![done("finished")]);
        start(&s.hub, s.id, "Go on").await;
        while s.f.script.requests("lead").len() < 2 || s.f.script.requests("x").is_empty() {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        end.add_permits(1);
        answer.add_permits(1);
        let over = until_phase(&mut s.window, GoalPhase::Reported);
        let over = tokio::time::timeout(Duration::from_secs(60), over).await;
        assert!(over.is_ok(), "stuck at round {round}");
        assert_eq!(s.f.script.requests("lead").len(), 3, "{round}");
        assert_eq!(answers(&s.f, "found"), 1, "{round}");
        s.clean();
    }
}

#[tokio::test(start_paused = true)]
async fn stop_ends_a_goal_that_waits_and_the_answer_starts_nothing() {
    for (name, whole) in [("wait-stop-goal", true), ("wait-stop-turn", false)] {
        let (mut s, held) = waiting(name).await;
        if whole {
            s.hub.stop_goal(s.id).await.unwrap();
        } else {
            // The Stop of a turn, though none runs.
            s.hub.cancel(s.id).await.unwrap();
            quiet().await;
            assert!(!goal(&s.hub, s.id).waiting);
        }
        let stopped = (GoalPhase::Stopped, Some(GoalReason::Stop));
        assert_eq!(reason(&s.hub, s.id), stopped);
        held.add_permits(1);
        quiet().await;
        assert_eq!(s.f.script.requests("lead").len(), 2);

        // The answer is kept for the next message.
        s.f.script.text("lead", "thanks");
        s.hub.send(s.id, "so?".into(), None).await.unwrap();
        one_turn(&mut s.window).await;
        assert_eq!(answers(&s.f, "found"), 1);
        quiet().await;
        assert_eq!(s.f.script.requests("lead").len(), 3);
        assert_eq!(reason(&s.hub, s.id), stopped);
    }
}

/// Stop, at every moment of the end of the turn: the turn is stored then, which
/// takes a while on the real clock.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_at_the_very_end_of_the_turn_is_never_missed() {
    for round in 0..80 {
        let s = served(&format!("wait-stop-end-{round}"));
        s.f.script.calls("lead", vec![later("x")]);
        let end = holds(&s.f, "lead", "I am waiting");
        let _answer = holds(&s.f, "x", "found");
        start(&s.hub, s.id, "Go on").await;
        while s.f.script.requests("lead").len() < 2 {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        end.add_permits(1);
        std::thread::sleep(Duration::from_micros(100 * round));
        s.hub.cancel(s.id).await.unwrap();
        let stopped = async {
            while goal(&s.hub, s.id).phase == GoalPhase::Running {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        };
        let stopped = tokio::time::timeout(Duration::from_secs(20), stopped).await;
        assert!(stopped.is_ok(), "missed at round {round}");
        assert_eq!(goal(&s.hub, s.id).reason, Some(GoalReason::Stop));
        s.clean();
    }
}

/// The same without background work: the goal would go on with a new turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_at_the_very_end_of_a_turn_stops_a_goal_that_goes_on() {
    for round in 0..80 {
        let s = served(&format!("go-on-stop-end-{round}"));
        s.f.script
            .calls("lead", vec![("read", json!({"path": "a.txt"}))]);
        let end = holds(&s.f, "lead", "One part is done");
        // The next turn, if one starts, never ends by itself.
        let _next = holds(&s.f, "lead", "another turn");
        start(&s.hub, s.id, "Go on").await;
        while s.f.script.requests("lead").len() < 2 {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        end.add_permits(1);
        std::thread::sleep(Duration::from_micros(100 * round));
        s.hub.cancel(s.id).await.unwrap();
        let stopped = async {
            while goal(&s.hub, s.id).phase == GoalPhase::Running {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        };
        let stopped = tokio::time::timeout(Duration::from_secs(5), stopped).await;
        assert!(stopped.is_ok(), "missed at round {round}");
        assert_eq!(goal(&s.hub, s.id).reason, Some(GoalReason::Stop));
        s.clean();
    }
}

#[tokio::test(start_paused = true)]
async fn a_message_is_read_while_the_goal_waits_and_the_wait_goes_on() {
    let (mut s, held) = waiting("wait-message").await;
    s.f.script.text("lead", "noted");
    s.hub.send(s.id, "use tabs".into(), None).await.unwrap();
    one_turn(&mut s.window).await;
    quiet().await;
    assert_eq!(s.f.script.requests("lead").len(), 3);
    let g = goal(&s.hub, s.id);
    assert_eq!((g.phase, g.waiting, g.turn), (GoalPhase::Running, true, 2));

    s.f.script.calls("lead", vec![done("finished")]);
    held.add_permits(1);
    until_phase(&mut s.window, GoalPhase::Reported).await;
    assert_eq!(answers(&s.f, "found"), 1);
    assert_eq!(s.f.script.requests("lead").len(), 4);
}

#[tokio::test(start_paused = true)]
async fn a_ticket_stopped_by_hand_starts_the_loop_again() {
    let (mut s, _held) = waiting("wait-ticket-stop").await;
    s.f.script.calls("lead", vec![done("without it")]);
    let ticket = s.hub.tasks().unwrap().list(s.id).unwrap()[0].id;
    s.hub.stop_task(s.id, ticket).unwrap();
    until_phase(&mut s.window, GoalPhase::Reported).await;
    quiet().await;
    assert_eq!(answers(&s.f, "stopped on request"), 1);
    assert_eq!(s.f.script.requests("lead").len(), 3);
}

#[tokio::test(start_paused = true)]
async fn an_answer_does_not_take_the_place_of_the_human_s() {
    let mut s = served("wait-question");
    s.f.script.calls(
        "lead",
        vec![
            later("x"),
            (
                "ask_user",
                json!({"questions": [{"title": "Which?", "kind": "single", "options": ["a", "b"]}]}),
            ),
        ],
    );
    let held = holds(&s.f, "x", "found");
    start(&s.hub, s.id, "Go on").await;
    one_turn(&mut s.window).await;
    assert!(!goal(&s.hub, s.id).waiting);
    held.add_permits(1);
    quiet().await;
    assert_eq!(s.f.script.requests("lead").len(), 1);
    assert!(s.hub.conversation(s.id).unwrap().awaiting_answer);

    s.f.script.calls("lead", vec![done("finished")]);
    s.hub.send(s.id, "a".into(), None).await.unwrap();
    until_phase(&mut s.window, GoalPhase::Reported).await;
    assert_eq!(answers(&s.f, "found"), 1);
}

/// The ticket of a cron run follows the turn: the goal would wait for itself.
#[tokio::test(start_paused = true)]
async fn a_cron_run_in_the_conversation_is_not_waited_for() {
    let mut s = served("wait-cron");
    s.hub.rename(s.id, "team log").unwrap();
    lead(
        &s.f,
        "[[cron]]\nname='daily'\nschedule='0 9 1 1 *'\nprompt='the report'\n\
         conversation='team log'\n",
    );
    s.hub.sync_cronjobs().unwrap();
    let end = holds(&s.f, "lead", "thinking");
    works(&s.f, "reported");
    s.f.script.calls("lead", vec![done("finished")]);
    start(&s.hub, s.id, "Go on").await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    let run = s.hub.run_cron("lead/daily").await.unwrap();
    assert_eq!((run.conversation, run.kind.as_str()), (s.id, "cron"));
    end.add_permits(1);
    let events = until_phase(&mut s.window, GoalPhase::Reported).await;
    let waited = |e: &Event| matches!(e, Event::Goal { goal: Some(g) } if g.waiting);
    assert!(!events.iter().any(waited), "{events:?}");
}

#[tokio::test(start_paused = true)]
async fn a_limit_stops_the_goal_even_if_work_goes_on() {
    let mut s = served("wait-limit");
    asks(&s.f, &["x"]);
    let held = holds(&s.f, "x", "found");
    s.hub
        .start_goal(s.id, "Go on".into(), 1, None, None, None)
        .await
        .unwrap();
    until_phase(&mut s.window, GoalPhase::Stopped).await;
    let g = goal(&s.hub, s.id);
    assert_eq!((g.reason, g.waiting), (Some(GoalReason::Turns), false));
    held.add_permits(1);
    quiet().await;
    assert_eq!(s.f.script.requests("lead").len(), 2);
}

/// An answer kept and read before the wait leaves its signal behind.
#[tokio::test(start_paused = true)]
async fn an_old_signal_starts_no_turn() {
    let mut s = served("wait-signal");
    asks(&s.f, &["x"]);
    let x = holds(&s.f, "x", "from x");
    s.hub.send(s.id, "hi".into(), None).await.unwrap();
    one_turn(&mut s.window).await;
    x.add_permits(1);
    quiet().await;

    asks(&s.f, &["y"]);
    let y = holds(&s.f, "y", "from y");
    start(&s.hub, s.id, "Go on").await;
    one_turn(&mut s.window).await;
    quiet().await;
    assert_eq!(s.f.script.requests("lead").len(), 4);
    assert_eq!(answers(&s.f, "from x"), 1);
    assert!(goal(&s.hub, s.id).waiting);

    s.f.script.calls("lead", vec![done("finished")]);
    y.add_permits(1);
    until_phase(&mut s.window, GoalPhase::Reported).await;
    assert_eq!(s.f.script.requests("lead").len(), 5);
}

#[tokio::test(start_paused = true)]
async fn the_wait_goes_on_once_the_conversation_is_opened_again() {
    // The model changes, which closes the conversation.
    let (mut s, held) = waiting("wait-reopen").await;
    s.f.script.calls("lead", vec![done("finished")]);
    s.hub.set_model(s.id, Some(("s", "lead"))).await.unwrap();
    s.window = s.hub.open(s.id).unwrap();
    quiet().await;
    assert_eq!(s.f.script.requests("lead").len(), 2);
    assert_eq!(
        s.hub.conversation(s.id).unwrap().state,
        Some(ConversationState::Idle)
    );
    held.add_permits(1);
    until_phase(&mut s.window, GoalPhase::Reported).await;
    quiet().await;
    assert_eq!(answers(&s.f, "found"), 1);
    assert_eq!(s.f.script.requests("lead").len(), 3);
    assert_eq!(goal(&s.hub, s.id).turn, 2);
}

#[tokio::test(start_paused = true)]
async fn an_answer_is_said_again_if_the_turn_it_started_fails_at_once() {
    let (mut s, held) = waiting("wait-fail").await;
    s.f.script.on("lead", Gate::Open, Reply::Fail);
    s.f.script.calls("lead", vec![done("finished")]);
    held.add_permits(1);
    until_phase(&mut s.window, GoalPhase::Reported).await;
    assert_eq!(s.f.script.requests("lead").len(), 4);
    assert_eq!(answers(&s.f, "found"), 1);
    // Once, and nothing is left of the turn that failed.
    let kept = history(&s.hub, s.id);
    assert_eq!(nudges(&kept).len(), 1, "{kept:?}");
}

#[tokio::test(start_paused = true)]
async fn a_new_model_does_not_leave_the_goal_waiting_for_a_window() {
    let (s, held) = waiting("wait-closed").await;
    s.hub.set_model(s.id, Some(("s", "other"))).await.unwrap();
    s.f.script.calls("other", vec![done("finished")]);
    held.add_permits(1);
    quiet().await;
    assert_eq!(reason(&s.hub, s.id), (GoalPhase::Reported, None));
}

const HOLD: &str = r#"{"verdict": "wait", "reason": "x has not answered"}"#;

/// The answer falls at every point of the end of the turn, while a reviewer
/// says that the bot waits: it would pause a goal whose answer is there.
#[tokio::test(start_paused = true)]
async fn an_answer_that_came_goes_before_what_the_reviewer_says() {
    for steps in 0..40 {
        let mut s = served("wait-reviewed");
        let (x, end) = (holds(&s.f, "x", "found"), Arc::new(Semaphore::new(0)));
        s.f.script.calls("lead", vec![later("x")]);
        s.f.script
            .on("lead", Gate::Open, Reply::Halves("I ", "wait", end.clone()));
        s.f.script.text("checker", HOLD);
        s.f.script.calls("lead", vec![done("finished")]);
        start(&s.hub, s.id, "Go on").await;
        while s.f.script.requests("lead").len() < 2 || s.f.script.requests("x").is_empty() {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        let first = steps % 2 == 0;
        if first { &x } else { &end }.add_permits(1);
        for _ in 0..steps / 2 {
            tokio::task::yield_now().await;
        }
        if first { &end } else { &x }.add_permits(1);
        quiet().await;
        assert_eq!(goal(&s.hub, s.id).phase, GoalPhase::Reported, "{steps}");
        assert_eq!(answers(&s.f, "found"), 1, "{steps}");
        s.window = s.hub.open(s.id).unwrap();
        s.clean();
    }
}

#[tokio::test(start_paused = true)]
async fn a_message_that_comes_while_the_reviewer_reads_goes_before_it() {
    let mut s = served("wait-reviewer-message");
    works(&s.f, "one");
    let read = Arc::new(Semaphore::new(0));
    let sure = r#"{"verdict": "done", "reason": "It is there"}"#;
    s.f.script
        .on("checker", Gate::Held(read.clone()), Reply::Text(sure));
    works(&s.f, "both");
    s.f.script.text("checker", sure);
    start(&s.hub, s.id, "Go on").await;
    while s.f.script.requests("checker").is_empty() {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    s.hub
        .send(s.id, "the other one too".into(), None)
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(1)).await;
    read.add_permits(1);
    until_phase(&mut s.window, GoalPhase::Reported).await;
    assert_eq!(goal(&s.hub, s.id).turn, 2);
    assert_eq!(s.f.script.requests("checker").len(), 2);
}

#[tokio::test(start_paused = true)]
async fn an_answer_that_comes_during_a_turn_that_fails_is_kept() {
    let mut s = served("wait-late-fail");
    asks(&s.f, &["x", "y"]);
    let (x, y) = (holds(&s.f, "x", "from x"), holds(&s.f, "y", "from y"));
    start(&s.hub, s.id, "Go on").await;
    one_turn(&mut s.window).await;
    let fail = Arc::new(Semaphore::new(0));
    s.f.script.on("lead", Gate::Held(fail.clone()), Reply::Fail);
    s.f.script.calls("lead", vec![done("finished")]);
    x.add_permits(1);
    while s.f.script.requests("lead").len() < 3 {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    y.add_permits(1);
    tokio::time::sleep(Duration::from_millis(10)).await;
    fail.add_permits(1);
    until_phase(&mut s.window, GoalPhase::Reported).await;
    assert_eq!((answers(&s.f, "from x"), answers(&s.f, "from y")), (1, 1));
}

/// 110 millionths per call.
#[tokio::test(start_paused = true)]
async fn what_works_in_the_background_counts_in_the_cap() {
    let mut s = served("wait-cap");
    asks(&s.f, &["x"]);
    let held = holds(&s.f, "x", "found");
    s.hub
        .start_goal(s.id, "Go on".into(), 20, Some(0.0003), None, None)
        .await
        .unwrap();
    one_turn(&mut s.window).await;
    quiet().await;
    assert_eq!(goal(&s.hub, s.id).spent_microusd, 220);
    held.add_permits(1);
    until_phase(&mut s.window, GoalPhase::Stopped).await;
    let g = goal(&s.hub, s.id);
    assert_eq!(g.reason, Some(GoalReason::Cap), "{g:?}");
    assert_eq!((g.spent_microusd, g.priced_calls), (330, 3));
    assert_eq!(s.f.script.requests("lead").len(), 2);
}

#[tokio::test(start_paused = true)]
async fn what_ends_after_the_goal_is_counted_too() {
    let (s, held) = waiting("wait-cost-late").await;
    let before = goal(&s.hub, s.id).spent_microusd;
    s.hub.stop_goal(s.id).await.unwrap();
    held.add_permits(1);
    quiet().await;
    let g = goal(&s.hub, s.id);
    assert_eq!(
        (g.phase, g.spent_microusd),
        (GoalPhase::Stopped, before + 110)
    );
}
