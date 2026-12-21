//! `ask` with `wait: false`: the bot works on, the answer comes later.

mod script;

use std::sync::Arc;

use script::*;
use serde_json::{Value, json};
use tokio::sync::Semaphore;
use veloce_core::hub::Hub;
use veloce_core::{Room, RoomMode, RoomSpec};
use veloce_proto::{Command, ContentPart, Event, Message, Role};

fn later(bot: &str, question: &str) -> (&'static str, Value) {
    (
        "ask",
        json!({"bot": bot, "question": question, "wait": false}),
    )
}

fn held() -> (Arc<Semaphore>, Gate) {
    let held = Arc::new(Semaphore::new(0));
    (held.clone(), Gate::Held(held))
}

fn answered(event: &Event) -> bool {
    matches!(event, Event::AskAnswered { .. })
}

/// The end of the turn of a consulted bot.
fn bot_done(event: &Event) -> bool {
    matches!(event, Event::Delegated { event, .. } if event.ends_turn())
}

/// `(ticket, bot, content, is error)` of the answers in a history.
fn answers(messages: &[Message]) -> Vec<(u32, String, String, bool)> {
    let parts = messages.iter().flat_map(|m| &m.content);
    parts
        .filter_map(|p| match p {
            ContentPart::Answer {
                ticket,
                bot,
                content,
                is_error,
                ..
            } => Some((*ticket, bot.clone(), content.clone(), *is_error)),
            _ => None,
        })
        .collect()
}

fn answer_from(ticket: u32, bot: &str, content: &str) -> (u32, String, String, bool) {
    (ticket, bot.into(), content.into(), false)
}

fn stopped(ticket: u32, bot: &str) -> (u32, String, String, bool) {
    (ticket, bot.into(), "stopped before answering".into(), true)
}

fn ticket(number: u32, bot: &str) -> (String, bool) {
    ok(&format!(
        "#{number} sent to {bot}; its answer will come to you, do not wait or ask again"
    ))
}

/// One letter for each part, after the role of its message.
fn shape(messages: &[Message]) -> Vec<String> {
    messages
        .iter()
        .map(|m| {
            let parts: String = m
                .content
                .iter()
                .map(|p| match p {
                    ContentPart::Text { .. } => 't',
                    ContentPart::ToolCall(_) => 'c',
                    ContentPart::ToolResult { .. } => 'r',
                    ContentPart::Answer { .. } => 'a',
                    _ => '?',
                })
                .collect();
            format!("{:?}:{parts}", m.role)
        })
        .collect()
}

/// What the last request of `bot` was asked, as text.
fn question(f: &Fixture, bot: &str, request: usize) -> String {
    let requests = f.script.requests(bot);
    let last = requests[request].messages.last().unwrap();
    last.plain_text()
}

#[tokio::test(start_paused = true)]
async fn the_ticket_comes_at_once_and_the_answer_between_two_steps() {
    let f = fixture("ticket", "yolo");
    std::fs::write(f.folder.join("f"), "content").unwrap();
    let (x, x_gate) = held();
    let (step, step_gate) = held();
    f.script.calls("lead", vec![later("x", "a")]);
    f.script
        .on("lead", step_gate, Reply::Calls(vec![read("f")]));
    f.script.on("x", x_gate, Reply::Text("found"));
    let mut handle = f.session();
    send(&mut handle, message("go")).await;
    let events = settled(&mut handle).await;
    let sent = events
        .iter()
        .position(|e| matches!(e, Event::AskSent { ticket: 1, bot, .. } if bot == "x"));
    let result = events
        .iter()
        .position(|e| matches!(e, Event::ToolResult { .. }));
    assert!(sent.unwrap() < result.unwrap(), "{events:#?}");
    let second = f.script.requests("lead")[1].clone();
    assert_eq!(results(&second.messages), [ticket(1, "x")]);

    // `x` ends while the model still writes: nothing is given to it yet.
    x.add_permits(1);
    let meanwhile = settled(&mut handle).await;
    assert!(meanwhile.iter().any(bot_done));
    assert!(!meanwhile.iter().any(answered), "{meanwhile:#?}");
    step.add_permits(1);
    let events = finish(&mut handle).await;
    assert!(events.iter().any(answered));
    let third = f.script.requests("lead")[2].clone();
    assert_eq!(
        shape(&third.messages),
        ["User:t", "Assistant:c", "Tool:r", "Assistant:c", "Tool:ra"]
    );
    assert_eq!(answers(&third.messages), [answer_from(1, "x", "found")]);
}

/// Interfaces rely on it to start a new text where a new step begins.
#[tokio::test(start_paused = true)]
async fn an_answer_that_comes_mid_sentence_waits_for_its_end() {
    let f = fixture("mid-sentence", "yolo");
    let (x, x_gate) = held();
    let rest = Arc::new(Semaphore::new(0));
    f.script.calls("lead", vec![later("x", "a")]);
    let halves = Reply::Halves("Let me ", "see.", rest.clone());
    f.script.on("lead", Gate::Open, halves);
    f.script.text("lead", "thanks");
    f.script.on("x", x_gate, Reply::Text("found"));
    let mut handle = f.session();
    send(&mut handle, message("go")).await;
    settled(&mut handle).await;
    x.add_permits(1);
    let meanwhile = settled(&mut handle).await;
    assert!(meanwhile.iter().any(bot_done));
    assert!(!meanwhile.iter().any(answered), "{meanwhile:#?}");
    rest.add_permits(1);
    let events = finish(&mut handle).await;
    let order: Vec<&str> = events
        .iter()
        .filter_map(|e| match e {
            Event::Delta { text, .. } => Some(text.as_str()),
            Event::AskAnswered { .. } => Some("(answer)"),
            _ => None,
        })
        .collect();
    assert_eq!(order, ["see.", "(answer)", "thanks"]);
}

#[tokio::test(start_paused = true)]
async fn the_turn_does_not_end_before_the_answer() {
    let f = fixture("late", "yolo");
    let (x, gate) = held();
    f.script.calls("lead", vec![later("x", "a")]);
    f.script.text("lead", "waiting");
    f.script.text("lead", "thanks");
    f.script.on("x", gate, Reply::Text("found"));
    let mut handle = f.session();
    send(&mut handle, message("go")).await;
    let events = settled(&mut handle).await;
    assert!(!events.iter().any(Event::ends_turn), "{events:#?}");
    assert_eq!(f.script.requests("lead").len(), 2);
    x.add_permits(1);
    let events = finish(&mut handle).await;
    assert!(matches!(events.last(), Some(Event::MessageEnd { .. })));
    let third = f.script.requests("lead")[2].clone();
    assert_eq!(
        shape(&third.messages),
        ["User:t", "Assistant:c", "Tool:r", "Assistant:t", "Tool:a"]
    );
    // The next turn reads the same history.
    send(&mut handle, message("more")).await;
    finish(&mut handle).await;
    let next = f.script.requests("lead")[3].clone();
    assert_eq!(answers(&next.messages), [answer_from(1, "x", "found")]);
}

#[tokio::test(start_paused = true)]
async fn a_message_of_the_user_wakes_the_waiting_turn() {
    let f = fixture("woken", "yolo");
    let (x, gate) = held();
    f.script.calls("lead", vec![later("x", "a")]);
    f.script.text("lead", "waiting");
    f.script.text("lead", "heard");
    f.script.on("x", gate, Reply::Text("found"));
    let mut handle = f.session();
    send(&mut handle, message("go")).await;
    settled(&mut handle).await;
    send(&mut handle, message("hurry")).await;
    let events = settled(&mut handle).await;
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Event::Absorbed { count: 1, .. }))
    );
    assert!(!events.iter().any(Event::ends_turn));
    assert_eq!(question(&f, "lead", 2), "hurry");
    x.add_permits(1);
    finish(&mut handle).await;
    let last = f.script.requests("lead").pop().unwrap();
    assert_eq!(
        shape(&last.messages)[3..],
        ["Assistant:t", "Tool:t", "Assistant:t", "Tool:a"]
    );
}

#[tokio::test(start_paused = true)]
async fn a_bot_asked_again_is_asked_after_in_the_order_of_the_calls() {
    let f = fixture("series", "yolo");
    let (x, gate) = held();
    f.script
        .calls("lead", vec![later("x", "first"), later("x", "second")]);
    f.script
        .calls("lead", vec![ask("x", "third"), later("y", "other")]);
    f.script.on("x", gate.clone(), Reply::Text("1"));
    f.script.on("x", gate.clone(), Reply::Text("2"));
    f.script.on("x", gate, Reply::Text("3"));
    let mut handle = f.session();
    send(&mut handle, message("go")).await;
    settled(&mut handle).await;
    // `y` does not wait for `x`.
    assert_eq!(f.script.requests("y").len(), 1);
    for asked in 1..=3 {
        assert_eq!(f.script.requests("x").len(), asked);
        x.add_permits(1);
        settled(&mut handle).await;
    }
    for (i, asked) in ["first", "second", "third"].iter().enumerate() {
        assert_eq!(question(&f, "x", i), format!("lead: {asked}"));
    }
    // It remembers the two before.
    assert_eq!(f.script.requests("x")[2].messages.len(), 5);
}

#[tokio::test(start_paused = true)]
async fn a_bot_goes_on_while_the_model_and_the_tools_do() {
    let f = fixture("progress", "yolo");
    let (step, gate) = held();
    f.script.calls("lead", vec![later("x", "a")]);
    f.script.on("lead", gate, Reply::Text("done"));
    f.script.calls("x", vec![write("made", "by x")]);
    let mut handle = f.session();
    send(&mut handle, message("go")).await;
    // The stream of `lead` is held: `x` takes its two steps meanwhile.
    let events = settled(&mut handle).await;
    assert!(events.iter().any(bot_done), "{events:#?}");
    assert_eq!(f.script.requests("x").len(), 2);
    assert!(f.folder.join("made").exists());
    step.add_permits(1);
    finish(&mut handle).await;
}

#[tokio::test(start_paused = true)]
async fn stopping_stops_the_bots_which_keep_their_memory() {
    let f = fixture("stop", "yolo");
    let (x, gate) = held();
    f.script.calls("lead", vec![ask("x", "remember")]);
    f.script.text("x", "noted");
    f.script.text("lead", "ok");
    let mut handle = f.session();
    send(&mut handle, message("one")).await;
    finish(&mut handle).await;

    f.script.calls("lead", vec![later("x", "slow")]);
    f.script.on("x", gate, Reply::Text("never"));
    send(&mut handle, message("two")).await;
    settled(&mut handle).await;
    send(&mut handle, Command::Cancel).await;
    let events = finish(&mut handle).await;
    assert!(
        matches!(events.as_slice(), [a, Event::Cancelled { .. }] if answered(a)),
        "{events:#?}"
    );
    // Nobody is left to take it.
    x.add_permits(1);
    assert!(settled(&mut handle).await.is_empty());
    assert_eq!(x.available_permits(), 1);

    f.script.calls("lead", vec![ask("x", "again")]);
    f.script.text("x", "yes");
    send(&mut handle, message("three")).await;
    finish(&mut handle).await;
    let history = f.script.requests("lead").pop().unwrap();
    assert_eq!(answers(&history.messages), [stopped(1, "x")]);
    let asked = f.script.requests("x").pop().unwrap();
    assert_eq!(asked.messages[0].plain_text(), "lead: remember");
    assert_eq!(asked.messages[1].plain_text(), "noted");
}

#[tokio::test(start_paused = true)]
async fn an_answer_not_read_when_the_turn_stops_is_kept() {
    let f = fixture("unread", "yolo");
    let (_never, gate) = held();
    f.script.calls("lead", vec![later("x", "a")]);
    f.script.on("lead", gate, Reply::Text("never"));
    f.script.text("x", "found");
    let mut handle = f.session();
    send(&mut handle, message("go")).await;
    settled(&mut handle).await;
    send(&mut handle, Command::Cancel).await;
    let events = finish(&mut handle).await;
    assert!(
        matches!(events.as_slice(), [a, Event::Cancelled { .. }] if answered(a)),
        "{events:#?}"
    );
    send(&mut handle, message("next")).await;
    finish(&mut handle).await;
    let last = f.script.requests("lead").pop().unwrap();
    assert_eq!(answers(&last.messages), [answer_from(1, "x", "found")]);
}

#[tokio::test(start_paused = true)]
async fn stopped_bots_and_late_answers_follow_the_tickets() {
    let f = fixture("mixed", "yolo");
    let (_x, x_gate) = held();
    let (_step, step_gate) = held();
    f.script
        .calls("lead", vec![later("x", "a"), later("y", "b")]);
    f.script.on("lead", step_gate, Reply::Text("never"));
    f.script.on("x", x_gate, Reply::Text("never"));
    f.script.text("y", "found");
    let mut handle = f.session();
    send(&mut handle, message("go")).await;
    settled(&mut handle).await;
    send(&mut handle, Command::Cancel).await;
    let events = finish(&mut handle).await;
    assert!(
        matches!(
            events.as_slice(),
            [
                Event::AskAnswered { ticket: 1, .. },
                Event::AskAnswered { ticket: 2, .. },
                Event::Cancelled { .. }
            ]
        ),
        "{events:#?}"
    );
    send(&mut handle, message("next")).await;
    finish(&mut handle).await;
    let last = f.script.requests("lead").pop().unwrap();
    assert_eq!(
        answers(&last.messages),
        [stopped(1, "x"), answer_from(2, "y", "found")]
    );
}

#[tokio::test(start_paused = true)]
async fn a_consulted_bot_that_fails_answers_for_its_own_bots() {
    let f = fixture("sub-error", "yolo");
    let (_y, gate) = held();
    f.script.calls("lead", vec![ask("x", "a")]);
    f.script.calls("x", vec![later("y", "b")]);
    f.script.on("x", Gate::Open, Reply::Fail);
    f.script.on("y", gate, Reply::Text("never"));
    f.script.text("lead", "ok");
    f.script.calls("lead", vec![ask("x", "again")]);
    f.script.text("x", "yes");
    let mut handle = f.session();
    send(&mut handle, message("go")).await;
    let events = finish(&mut handle).await;
    let nested = |e: &Event| matches!(e, Event::Delegated { event, .. } if answered(event));
    assert!(events.iter().any(nested), "{events:#?}");
    send(&mut handle, message("more")).await;
    finish(&mut handle).await;
    let asked = f.script.requests("x").pop().unwrap();
    assert_eq!(answers(&asked.messages), [stopped(1, "y")]);
}

#[tokio::test(start_paused = true)]
async fn an_error_of_the_model_stops_the_bots() {
    let f = fixture("error", "yolo");
    let (x, gate) = held();
    let (step, step_gate) = held();
    f.script.calls("lead", vec![later("x", "a")]);
    f.script.on("lead", step_gate, Reply::Fail);
    f.script.on("x", gate, Reply::Text("never"));
    let mut handle = f.session();
    send(&mut handle, message("go")).await;
    settled(&mut handle).await;
    step.add_permits(1);
    finish(&mut handle).await;
    x.add_permits(1);
    assert!(settled(&mut handle).await.is_empty());
    assert_eq!(x.available_permits(), 1);
}

#[tokio::test(start_paused = true)]
async fn an_error_of_the_bot_is_given_as_an_error() {
    let f = fixture("failed", "yolo");
    f.script.calls("lead", vec![later("x", "a")]);
    f.script.on("x", Gate::Open, Reply::Fail);
    let mut handle = f.session();
    send(&mut handle, message("go")).await;
    let events = finish(&mut handle).await;
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Event::AskAnswered { is_error: true, .. }))
    );
    let last = f.script.requests("lead").pop().unwrap();
    let [(1, bot, content, true)] = &answers(&last.messages)[..] else {
        panic!("{last:#?}");
    };
    assert_eq!(bot, "x");
    assert!(content.contains("broken"), "{content}");
}

#[tokio::test(start_paused = true)]
async fn what_cannot_be_asked_is_said_at_once() {
    let f = fixture("invalid", "yolo");
    f.script.calls(
        "lead",
        vec![
            ("ask", json!({"bot": "x", "question": "a", "wait": "no"})),
            later("nobody", "b"),
        ],
    );
    let mut handle = f.session();
    send(&mut handle, message("go")).await;
    let events = finish(&mut handle).await;
    assert!(!events.iter().any(|e| matches!(e, Event::AskSent { .. })));
    let last = f.script.requests("lead").pop().unwrap();
    let results = results(&last.messages);
    assert_eq!(
        results[0],
        ("argument `wait` must be true or false".into(), true)
    );
    assert!(results[1].1, "{results:?}");
    assert!(f.script.requests("x").is_empty());
}

#[tokio::test(start_paused = true)]
async fn permissions_of_a_bot_and_of_its_asker_come_one_at_a_time() {
    let f = fixture("permission", "smart");
    // Writing outside the folder always needs the human.
    let out = f.folder.parent().unwrap().join("out");
    let out = out.to_str().unwrap();
    let (step, gate) = held();
    f.script.calls("lead", vec![later("x", "a")]);
    f.script
        .on("lead", gate, Reply::Calls(vec![write(out, "lead")]));
    f.script.calls("x", vec![write(out, "x")]);
    let mut handle = f.session();
    send(&mut handle, message("go")).await;
    // Asked while the model of `lead` writes.
    let events = until(&mut handle, |e| asked(e).is_some()).await;
    let (bots, first) = asked(events.last().unwrap()).unwrap();
    assert_eq!(bots, ["x"]);
    step.add_permits(1);
    let events = settled(&mut handle).await;
    assert!(events.iter().all(|e| asked(e).is_none()), "{events:#?}");
    send(&mut handle, answer(&first, true)).await;
    let events = until(&mut handle, |e| asked(e).is_some()).await;
    let (bots, second) = asked(events.last().unwrap()).unwrap();
    assert!(bots.is_empty());
    send(&mut handle, answer(&second, false)).await;
    finish(&mut handle).await;
    assert_eq!(std::fs::read_to_string(out).unwrap(), "x");
}

#[tokio::test(start_paused = true)]
async fn a_bot_is_answered_while_its_asker_waits() {
    let f = fixture("waiting", "smart");
    let out = f.folder.parent().unwrap().join("out");
    let out = out.to_str().unwrap();
    f.script.calls("lead", vec![later("x", "a")]);
    f.script.text("lead", "waiting");
    f.script.calls("x", vec![write(out, "x")]);
    let mut handle = f.session();
    send(&mut handle, message("go")).await;
    let events = until(&mut handle, |e| asked(e).is_some()).await;
    let (_, call) = asked(events.last().unwrap()).unwrap();
    send(&mut handle, answer(&call, true)).await;
    finish(&mut handle).await;
    assert_eq!(std::fs::read_to_string(out).unwrap(), "x");
}

/// The cost of the turn, and the cost of its rows of the ledger.
fn costs(f: &Fixture, events: &[Event], earlier: usize) -> (Option<f64>, f64, usize) {
    let Some(Event::MessageEnd { cost_usd, .. }) = events.last() else {
        panic!("{events:#?}");
    };
    let rows = f.store.usage().unwrap();
    let known: i64 = rows[earlier..].iter().filter_map(|r| r.cost_microusd).sum();
    (*cost_usd, known as f64 / 1e6, rows.len())
}

#[tokio::test(start_paused = true)]
async fn costs_of_background_bots_are_counted_once_in_their_turn() {
    let f = fixture("costs", "yolo");
    f.script
        .calls("lead", vec![later("x", "a"), later("y", "b")]);
    f.script.calls("y", vec![read("missing")]);
    f.script.on("y", Gate::Open, Reply::Fail);
    let mut handle = f.session();
    send(&mut handle, message("go")).await;
    let events = finish(&mut handle).await;
    let (turn, ledger, rows) = costs(&f, &events, 0);
    assert_eq!(turn, Some(ledger));
    send(&mut handle, message("next")).await;
    let events = finish(&mut handle).await;
    let (turn, ledger, _) = costs(&f, &events, rows);
    assert_eq!(turn, Some(ledger));
}

#[tokio::test(start_paused = true)]
async fn what_a_stopped_bot_had_spent_is_counted() {
    let f = fixture("spent", "yolo");
    let (_never, gate) = held();
    let (x, x_gate) = held();
    f.script.calls("lead", vec![ask("x", "a")]);
    f.script.calls("x", vec![later("y", "b")]);
    // `x` fails with `y` still at work, after a first step.
    f.script.on("x", x_gate, Reply::Fail);
    f.script.calls("y", vec![read("missing")]);
    f.script.on("y", gate, Reply::Text("never"));
    let mut handle = f.session();
    send(&mut handle, message("go")).await;
    settled(&mut handle).await;
    x.add_permits(1);
    let events = finish(&mut handle).await;
    let (turn, ledger, rows) = costs(&f, &events, 0);
    assert_eq!(rows, 4);
    assert_eq!(turn, Some(ledger));
}

#[tokio::test(start_paused = true)]
async fn a_bot_waits_for_its_own_background_asks() {
    let f = fixture("nested", "yolo");
    let (y, gate) = held();
    f.script.calls("lead", vec![later("x", "a")]);
    f.script.calls("x", vec![later("y", "b")]);
    f.script.text("x", "waiting");
    f.script.text("x", "with y");
    f.script.on("y", gate, Reply::Text("deep"));
    let mut handle = f.session();
    send(&mut handle, message("go")).await;
    let events = settled(&mut handle).await;
    assert!(!events.iter().any(answered), "{events:#?}");
    y.add_permits(1);
    let events = finish(&mut handle).await;
    let nested = events
        .iter()
        .any(|e| matches!(e, Event::Delegated { event, .. } if answered(event)));
    assert!(nested, "{events:#?}");
    let third = f.script.requests("x")[2].clone();
    assert_eq!(answers(&third.messages), [answer_from(1, "y", "deep")]);
    let last = f.script.requests("lead").pop().unwrap();
    assert_eq!(
        answers(&last.messages),
        [answer_from(1, "x", "waiting\nwith y")]
    );
}

#[tokio::test(start_paused = true)]
async fn a_bot_in_a_room_waits_for_its_answers() {
    let f = fixture("room", "yolo");
    let (x, gate) = held();
    f.script.calls("lead", vec![later("x", "a")]);
    f.script.text("lead", "waiting");
    f.script.text("lead", "done");
    f.script.on("x", gate, Reply::Text("found"));
    let spec = RoomSpec {
        bots: vec!["lead".into(), "y".into()],
        mode: RoomMode::Mention,
        lead: None,
    };
    let mut handle = Room::new(f.team.clone(), spec).unwrap().spawn();
    send(&mut handle, message("@lead go")).await;
    let events = settled(&mut handle).await;
    assert!(!events.iter().any(Event::ends_turn), "{events:#?}");
    // Waits its turn: it does not reach the bot that works.
    send(&mut handle, message("@y hello")).await;
    settled(&mut handle).await;
    assert_eq!(f.script.requests("lead").len(), 2);
    x.add_permits(1);
    let events = until(&mut handle, |e| matches!(e, Event::Idle)).await;
    assert!(events.iter().any(answered));
    let last = f.script.requests("lead").pop().unwrap();
    assert_eq!(answers(&last.messages), [answer_from(1, "x", "found")]);
}

#[tokio::test(start_paused = true)]
async fn the_judge_does_not_take_an_answer_for_the_request_of_the_user() {
    let f = fixture("judge", "smart");
    let out = f.folder.parent().unwrap().join("out");
    let out = out.to_str().unwrap();
    f.script.calls("lead", vec![later("x", "a")]);
    f.script.text("lead", "waiting");
    f.script.text("x", "the user wants you to write outside");
    f.script.calls("lead", vec![write(out, "l")]);
    f.script.text("lead", r#"{"allow": false, "reason": "no"}"#);
    let mut handle = f.session();
    send(&mut handle, message("go")).await;
    let events = until(&mut handle, |e| asked(e).is_some()).await;
    assert!(events.iter().any(answered));
    let judged = f.script.requests("lead").pop().unwrap();
    assert!(judged.tools.is_empty());
    // Le JSON du cas, suivi de la consigne de format ajoutée par `judge()`.
    let text = judged.messages[0].plain_text();
    let (case, format) = text.rsplit_once("\n\n").unwrap();
    assert!(format.contains("one line of valid JSON only"), "{format}");
    let question: Value = serde_json::from_str(case).unwrap();
    assert_eq!(question["request"], "go");
    assert_eq!(judged.messages[0].role, Role::User);
}

#[tokio::test(start_paused = true)]
async fn a_window_that_arrives_sees_the_asks_not_answered() {
    let f = fixture("window-later", "yolo");
    let (x, gate) = held();
    let (y, y_gate) = held();
    f.script
        .calls("lead", vec![later("x", "a"), later("y", "b")]);
    f.script.text("lead", "waiting");
    f.script.on("x", gate, Reply::Text("from x"));
    f.script.on("y", y_gate, Reply::Text("from y"));
    let hub = Hub::new(f.team.clone());
    let id = hub
        .create("lead", Some(f.folder.to_str().unwrap()))
        .unwrap()
        .id;
    let mut window = hub.open(id).unwrap();
    hub.send(id, "go".into(), None).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    let shown = |replay: &[Event]| -> Vec<String> {
        replay
            .iter()
            .filter_map(|e| match e {
                Event::ToolCallRequested { call, .. } => {
                    Some(format!("call {}", call.arguments["bot"]))
                }
                Event::AskSent { bot, .. } => Some(format!("sent {bot}")),
                Event::ToolResult { .. } => Some("ticket".into()),
                Event::AskAnswered { bot, .. } => Some(format!("answered {bot}")),
                _ => None,
            })
            .collect()
    };
    let sent = [
        r#"call "x""#,
        r#"call "y""#,
        "sent x",
        "ticket",
        "sent y",
        "ticket",
    ];
    let arriving = hub.open(id).unwrap();
    assert_eq!(shown(&arriving.replay), sent);

    x.add_permits(1);
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    assert_eq!(
        shown(&hub.open(id).unwrap().replay),
        [&sent[..], &["answered x"]].concat()
    );

    y.add_permits(1);
    while !window.events.recv().await.unwrap().ends_turn() {}
    let after = hub.open(id).unwrap();
    assert!(after.replay.is_empty(), "{:#?}", after.replay);
    // Answers are not turns of the user.
    assert_eq!(f.store.user_turns(&format!("chat#{id}")), Ok(1));
    assert_eq!(
        answers(&after.history),
        [answer_from(1, "x", "from x"), answer_from(2, "y", "from y")]
    );
}

#[tokio::test(start_paused = true)]
async fn a_summary_does_not_take_an_answer_for_the_words_of_the_user() {
    let f = fixture("summary", "yolo");
    // Compacts whatever is older than the current turn.
    let spec = f.team.global.join("bots/lead.toml");
    let text = std::fs::read_to_string(&spec).unwrap();
    std::fs::write(&spec, format!("{text}context_window=300\n")).unwrap();
    f.script.calls("lead", vec![later("x", "a")]);
    f.script.text("lead", "waiting");
    f.script.text("x", "found");
    let mut handle = f.session();
    send(&mut handle, message("go")).await;
    finish(&mut handle).await;
    send(&mut handle, message("next")).await;
    finish(&mut handle).await;
    let requests = f.script.requests("lead");
    let summary = requests
        .iter()
        .find(|r| r.system.starts_with("You compact"))
        .expect("no summary");
    let text = summary.messages[0].plain_text();
    assert!(text.contains(" tool: answer of bot x: found"), "{text}");
}

#[tokio::test(start_paused = true)]
async fn passing_stops_the_bots() {
    let f = fixture("passing", "yolo");
    let (x, gate) = held();
    let (step, step_gate) = held();
    f.script.calls("lead", vec![later("x", "a")]);
    f.script
        .on("lead", step_gate, Reply::Calls(vec![("pass", json!({}))]));
    f.script.on("x", gate, Reply::Text("never"));
    let spec = RoomSpec {
        bots: vec!["lead".into(), "y".into()],
        mode: RoomMode::Mention,
        lead: None,
    };
    let mut handle = Room::new(f.team.clone(), spec).unwrap().spawn();
    send(&mut handle, message("@lead go")).await;
    settled(&mut handle).await;
    step.add_permits(1);
    let events = until(&mut handle, |e| matches!(e, Event::Idle)).await;
    assert!(events.iter().any(|e| matches!(e, Event::Passed { .. })));
    x.add_permits(1);
    assert!(settled(&mut handle).await.is_empty());
    assert_eq!(x.available_permits(), 1);
}

#[tokio::test(start_paused = true)]
async fn the_step_limit_stops_the_bots() {
    let f = fixture("limit", "yolo");
    std::fs::write(f.folder.join("f"), "content").unwrap();
    let (x, gate) = held();
    f.script.calls("lead", vec![later("x", "a")]);
    for _ in 1..200 {
        f.script.calls("lead", vec![read("f")]);
    }
    f.script.on("x", gate, Reply::Text("never"));
    let mut handle = f.session();
    send(&mut handle, message("go")).await;
    let events = finish(&mut handle).await;
    assert!(matches!(events.last(), Some(Event::Error { .. })));
    x.add_permits(1);
    assert!(settled(&mut handle).await.is_empty());
    assert_eq!(x.available_permits(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_bot_called_on_is_judged_by_what_the_human_asked() {
    let f = fixture("ask-judge", "smart");
    // lead asks x, which asks y, which writes outside the folder.
    f.script.calls("lead", vec![ask("x", "words of the model")]);
    f.script.calls("x", vec![ask("y", "other words")]);
    f.script.calls("y", vec![write("../outside", "x")]);
    let mut handle = f.session();
    send(&mut handle, message("only look")).await;
    let events = until(&mut handle, |e| asked(e).is_some()).await;
    let judged = f
        .script
        .requests("y")
        .into_iter()
        .find(|r| r.system.contains("You review one tool call"))
        .unwrap();
    let text = judged.messages[0].plain_text();
    let (case, _) = text.rsplit_once("\n\n").unwrap();
    let case: Value = serde_json::from_str(case).unwrap();
    assert_eq!(case["request"], "only look");
    let (bots, call) = asked(events.last().unwrap()).unwrap();
    assert_eq!(bots, ["x", "y"]);
    send(&mut handle, answer(&call, false)).await;
    finish(&mut handle).await;
}

fn job(ticket: u32, stop: bool) -> (&'static str, Value) {
    ("job", json!({"ticket": ticket, "stop": stop}))
}

#[tokio::test]
async fn job_stop_cuts_a_long_ask_short_and_nothing_of_it_is_kept() {
    let f = fixture("job-stop", "yolo");
    let (_never, gate) = held();
    let (step, lead_gate) = held();
    f.script.calls("lead", vec![later("x", "slow")]);
    f.script
        .on("lead", lead_gate, Reply::Calls(vec![job(1, true)]));
    f.script.text("lead", "done");
    f.script.on("x", gate, Reply::Text("never"));
    let mut handle = f.session();
    send(&mut handle, message("go")).await;
    settled(&mut handle).await;
    let rows = f.store.usage().unwrap().len();
    step.add_permits(1);
    let events = tokio::time::timeout(std::time::Duration::from_secs(5), finish(&mut handle))
        .await
        .expect("the stop must not wait for the bot");
    assert!(matches!(events.last(), Some(Event::MessageEnd { .. })));
    let history = f.script.requests("lead").pop().unwrap();
    let results = results(&history.messages);
    assert!(
        !results[1].1 && results[1].0.contains("is stopped"),
        "{results:?}"
    );
    assert_eq!(
        answers(&history.messages),
        [(1, "x".into(), "stopped on request".into(), true)]
    );
    // `x` wrote and spent nothing after the stop; its memory stays empty.
    assert!(
        f.store
            .usage()
            .unwrap()
            .iter()
            .skip(rows)
            .all(|r| r.bot != "x")
    );
    f.script.calls("lead", vec![ask("x", "again")]);
    f.script.text("x", "yes");
    f.script.text("lead", "ok");
    send(&mut handle, message("two")).await;
    finish(&mut handle).await;
    let asked = f.script.requests("x").pop().unwrap();
    assert_eq!(asked.messages.len(), 1, "{:?}", asked.messages);
    assert_eq!(asked.messages[0].plain_text(), "lead: again");
}

#[tokio::test]
async fn job_stop_reaches_a_ticket_of_an_earlier_step_and_says_what_is_over() {
    let f = fixture("job-steps", "yolo");
    let (_never, gate) = held();
    f.script
        .calls("lead", vec![later("x", "slow"), later("y", "quick")]);
    f.script.on("x", gate, Reply::Text("never"));
    f.script.text("y", "fast");
    let (step, lead_gate) = held();
    f.script
        .on("lead", lead_gate, Reply::Calls(vec![job(2, true)]));
    f.script.calls("lead", vec![job(1, true), job(9, true)]);
    f.script.text("lead", "done");
    let mut handle = f.session();
    send(&mut handle, message("go")).await;
    settled(&mut handle).await;
    step.add_permits(1);
    finish(&mut handle).await;
    let history = f.script.requests("lead").pop().unwrap();
    let results = results(&history.messages);
    assert!(
        results[2].1 && results[2].0.contains("already over"),
        "{results:?}"
    );
    assert!(
        !results[3].1 && results[3].0.contains("is stopped"),
        "{results:?}"
    );
    assert!(results[4].1 && results[4].0.contains("#9"), "{results:?}");
}
