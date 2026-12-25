//! Spending limits. Every call of the scripted bots costs 110 millionths of a
//! dollar: 100 tokens in and 10 out, at one dollar per million.

mod script;

use std::sync::Arc;

use script::*;
use serde_json::json;
use tokio::sync::{Barrier, Semaphore};
use veloce_core::limits::{FILE, Limits};
use veloce_core::{Handle, Session};
use veloce_proto::{ContentPart, Event, Message, Role};

fn limit(f: &Fixture, turn: Option<u64>, day: Option<u64>) {
    let limits = Limits {
        turn_microusd: turn,
        day_microusd: day,
        room_microusd: None,
        max_steps: None,
    };
    limits.save(&f.team.global).unwrap();
}

async fn say(handle: &mut Handle, text: &str) -> Vec<Event> {
    send(handle, message(text)).await;
    finish(handle).await
}

fn stopped(events: &[Event], with: &str) -> bool {
    matches!(events.last(), Some(Event::Error { message }) if message.contains(with))
}

fn answered(events: &[Event]) -> bool {
    matches!(events.last(), Some(Event::MessageEnd { .. }))
}

/// Every call of a tool has its result right after it.
fn valid(messages: &[Message]) {
    for (i, message) in messages.iter().enumerate() {
        for part in &message.content {
            let ContentPart::ToolCall(call) = part else {
                continue;
            };
            let next = messages.get(i + 1).filter(|m| m.role == Role::Tool);
            let found = next.is_some_and(|m| {
                m.content.iter().any(
                    |p| matches!(p, ContentPart::ToolResult { call_id, .. } if *call_id == call.id),
                )
            });
            assert!(found, "call {} without result: {messages:#?}", call.id);
        }
    }
}

#[tokio::test(start_paused = true)]
async fn the_limit_of_a_turn_adds_up_its_parallel_branches() {
    let f = fixture("limit-turn", "yolo");
    std::fs::write(f.folder.join("f"), "content").unwrap();
    // Each branch alone stays far below: only their sum passes it.
    limit(&f, Some(200), None);
    let barrier = Arc::new(Barrier::new(2));
    f.script.calls("lead", vec![ask("x", "a"), ask("y", "b")]);
    for bot in ["x", "y"] {
        let reply = Reply::Calls(vec![read("f")]);
        f.script.on(bot, Gate::Met(barrier.clone()), reply);
    }
    let mut handle = f.session();
    let events = say(&mut handle, "go").await;

    assert!(stopped(&events, "per turn"), "{events:#?}");
    assert!(stopped(&events, "0.0003"), "{events:#?}");
    for bot in ["lead", "x", "y"] {
        assert_eq!(f.script.requests(bot).len(), 1, "{bot}");
    }

    // The next turn starts its own count, and the history is whole.
    let events = say(&mut handle, "again").await;
    assert!(answered(&events), "{events:#?}");
    let request = f.script.requests("lead").pop().unwrap();
    valid(&request.messages);
    assert_eq!(results(&request.messages).len(), 2);
    assert!(results(&request.messages).iter().all(|(_, error)| *error));
}

#[tokio::test(start_paused = true)]
async fn an_ask_still_at_work_is_closed_when_the_turn_stops() {
    let f = fixture("limit-ticket", "yolo");
    limit(&f, Some(200), None);
    let call = ("ask", json!({"bot": "x", "question": "q", "wait": false}));
    f.script.calls("lead", vec![call]);
    let held = Arc::new(Semaphore::new(0));
    f.script.on("x", Gate::Held(held), Reply::Text("never"));
    f.script.text("lead", "waiting");
    let mut handle = f.session();
    let events = say(&mut handle, "go").await;

    assert!(stopped(&events, "per turn"), "{events:#?}");
    let events = say(&mut handle, "again").await;
    assert!(answered(&events), "{events:#?}");
    let request = f.script.requests("lead").pop().unwrap();
    valid(&request.messages);
    let parts = request.messages.iter().flat_map(|m| &m.content);
    let closed = parts
        .filter(|p| matches!(p, ContentPart::Answer { is_error: true, content, .. } if content == "stopped before answering"));
    assert_eq!(closed.count(), 1);
}

#[tokio::test(start_paused = true)]
async fn the_limit_of_a_day_covers_every_conversation() {
    let f = fixture("limit-day", "yolo");
    limit(&f, None, Some(200));
    let mut first = f.session();
    assert!(answered(&say(&mut first, "one").await));
    let conversation = f.team.conversation("lead", true).unwrap();
    let mut second = Session::resume(f.team.clone(), &conversation)
        .unwrap()
        .spawn();
    assert!(answered(&say(&mut second, "two").await));

    for handle in [&mut first, &mut second] {
        let events = say(handle, "three").await;
        assert!(stopped(&events, "Daily"), "{events:#?}");
    }
    assert_eq!(f.script.requests("lead").len(), 2);

    // Raised, it counts from the next call.
    limit(&f, None, Some(1_000));
    assert!(answered(&say(&mut first, "four").await));
    let request = f.script.requests("lead").pop().unwrap();
    valid(&request.messages);
    // The refused message is read with the next one.
    let read: Vec<String> = request.messages.iter().map(|m| m.plain_text()).collect();
    assert_eq!(
        (read.len(), &read[2..]),
        (4, &["three".into(), "four".into()][..])
    );
}

#[tokio::test(start_paused = true)]
async fn zero_stops_billed_calls_and_not_the_subscription() {
    let f = fixture("limit-zero", "yolo");
    let config = std::fs::read_to_string(f.team.global.join("config.toml")).unwrap();
    let config = format!("{config}[providers.c]\nkind='claude-code'\n");
    std::fs::write(f.team.global.join("config.toml"), config).unwrap();
    let spec = "name='x'\nprovider='c'\nmodel='x'\n";
    std::fs::write(f.team.global.join("bots/x.toml"), spec).unwrap();
    limit(&f, Some(0), Some(0));

    let events = say(&mut f.session(), "go").await;
    assert!(stopped(&events, "limit"), "{events:#?}");
    assert!(f.script.requests("lead").is_empty());

    let mut free = Session::from_team(f.team.clone(), "x").unwrap().spawn();
    assert!(answered(&say(&mut free, "go").await));
}

#[tokio::test(start_paused = true)]
async fn calls_without_a_price_are_not_counted() {
    let f = fixture("limit-unpriced", "yolo");
    let config = "[providers.s]\nkind='mock'\n";
    std::fs::write(f.team.global.join("config.toml"), config).unwrap();
    limit(&f, Some(1), Some(1));
    f.script.calls("lead", vec![ask("x", "a")]);
    let mut handle = f.session();
    assert!(answered(&say(&mut handle, "one").await));
    assert!(answered(&say(&mut handle, "two").await));
    assert_eq!(f.store.today().unwrap().spent_microusd, 0);
    assert_eq!(f.store.usage().unwrap().len(), 4);
}

#[tokio::test(start_paused = true)]
async fn an_unreadable_file_refuses_billed_calls() {
    let f = fixture("limit-broken", "yolo");
    std::fs::write(f.team.global.join(FILE), "{").unwrap();
    let mut handle = f.session();
    let events = say(&mut handle, "go").await;
    assert!(stopped(&events, FILE), "{events:#?}");
    assert!(f.script.requests("lead").is_empty());
    limit(&f, None, None);
    assert!(answered(&say(&mut handle, "go").await));
}

#[tokio::test(start_paused = true)]
async fn past_a_limit_the_judge_allows_nothing_and_is_not_asked() {
    let f = fixture("limit-judge", "smart");
    limit(&f, Some(100), None);
    f.script.calls("lead", vec![write("../outside", "x")]);
    let mut handle = f.session();
    send(&mut handle, message("go")).await;
    let events = until(&mut handle, |e| asked(e).is_some()).await;
    let refused = |e: &Event| matches!(e, Event::Judged { allowed: false, .. });
    assert!(events.iter().any(refused), "{events:#?}");
    let (_, call) = asked(events.last().unwrap()).unwrap();
    send(&mut handle, answer(&call, false)).await;
    assert!(stopped(&finish(&mut handle).await, "per turn"));
    assert_eq!(f.script.requests("lead").len(), 1);
}

#[tokio::test(start_paused = true)]
async fn past_a_limit_there_is_no_reflection() {
    for (max, requests) in [(None, 2), (Some(100), 1)] {
        let f = fixture(&format!("limit-reflect-{requests}"), "yolo");
        let spec = "name='lead'\nprovider='s'\nmodel='lead'\ntools=['memory']\nreflect_every=1\n";
        std::fs::write(f.team.global.join("bots/lead.toml"), spec).unwrap();
        limit(&f, max, None);
        assert!(answered(&say(&mut f.session(), "go").await));
        assert_eq!(f.script.requests("lead").len(), requests);
    }
}

#[tokio::test(start_paused = true)]
async fn past_a_limit_the_history_is_not_summarised() {
    for (max, requests) in [(None, 3), (Some(100), 1)] {
        let f = fixture(&format!("limit-compact-{requests}"), "yolo");
        let spec = "name='lead'\nprovider='s'\nmodel='lead'\ncontext_window=10\n";
        std::fs::write(f.team.global.join("bots/lead.toml"), spec).unwrap();
        limit(&f, None, max);
        let mut handle = f.session();
        assert!(answered(&say(&mut handle, "one").await));
        say(&mut handle, "two").await;
        // One reply, then a summary and a reply.
        assert_eq!(f.script.requests("lead").len(), requests);
    }
}

#[tokio::test(start_paused = true)]
async fn no_file_tool_reaches_the_limits() {
    let f = fixture("limit-private", "yolo");
    limit(&f, None, Some(1_000_000));
    let path = f.team.global.join(FILE);
    let call = write(path.to_str().unwrap(), "{}");
    f.script.calls("lead", vec![call]);
    assert!(answered(&say(&mut f.session(), "go").await));
    let request = f.script.requests("lead").pop().unwrap();
    let (content, is_error) = results(&request.messages).remove(0);
    assert!(is_error && content.contains("private"), "{content}");
    assert_eq!(
        Limits::load(&f.team.global).unwrap().day_microusd,
        Some(1_000_000)
    );
}

fn steps(f: &Fixture, max: u32) {
    let limits = Limits {
        max_steps: Some(max),
        ..Limits::default()
    };
    limits.save(&f.team.global).unwrap();
}

/// `bot` reads a file `times` times over, one call per step.
fn loops(f: &Fixture, bot: &'static str, times: usize) {
    std::fs::write(f.folder.join("f"), "content").unwrap();
    for _ in 0..times {
        f.script.calls(bot, vec![read("f")]);
    }
}

#[tokio::test(start_paused = true)]
async fn a_turn_stops_after_its_steps_and_keeps_its_work() {
    // Without a file, or with one written before the steps could be set.
    for (name, file, max) in [
        ("none", None, 200),
        (
            "old",
            Some(r#"{"turn_microusd":null,"day_microusd":null}"#),
            200,
        ),
        (
            "set",
            Some(r#"{"turn_microusd":null,"day_microusd":null,"max_steps":3}"#),
            3,
        ),
    ] {
        let f = fixture(&format!("steps-{name}"), "yolo");
        if let Some(file) = file {
            std::fs::write(f.team.global.join(FILE), file).unwrap();
        }
        loops(&f, "lead", max);
        let mut handle = f.session();
        let events = say(&mut handle, "go").await;
        let said = format!("Stopped after {max} tool steps");
        assert!(stopped(&events, &said), "{name}: {:?}", events.last());
        assert_eq!(f.script.requests("lead").len(), max, "{name}");

        assert!(answered(&say(&mut handle, "continue").await));
        let request = f.script.requests("lead").pop().unwrap();
        valid(&request.messages);
        assert_eq!(results(&request.messages).len(), max, "{name}");
    }
}

#[tokio::test(start_paused = true)]
async fn each_bot_counts_its_own_steps_of_the_value_read_at_the_start() {
    let f = fixture("steps-consulted", "yolo");
    steps(&f, 2);
    f.script.calls("lead", vec![ask("x", "a")]);
    loops(&f, "x", 2);
    let mut handle = f.session();
    let events = say(&mut handle, "go").await;
    // `x` stopped at its second step; `lead` still had one of its own.
    assert!(answered(&events), "{events:#?}");
    assert_eq!(f.script.requests("x").len(), 2);
    assert_eq!(f.script.requests("lead").len(), 2);
    let request = f.script.requests("lead").pop().unwrap();
    let (content, is_error) = results(&request.messages).remove(0);
    assert!(
        is_error && content.contains("Stopped after 2 tool steps"),
        "{content}"
    );

    // Changed while the turn runs: it counts from the next one.
    let held = Arc::new(Semaphore::new(0));
    f.script.on(
        "lead",
        Gate::Held(held.clone()),
        Reply::Calls(vec![read("f")]),
    );
    loops(&f, "lead", 1);
    send(&mut handle, message("again")).await;
    settled(&mut handle).await;
    steps(&f, 50);
    held.add_permits(1);
    let events = finish(&mut handle).await;
    assert!(
        stopped(&events, "Stopped after 2 tool steps"),
        "{events:#?}"
    );
}

#[tokio::test(start_paused = true)]
async fn an_unreadable_file_leaves_the_subscription_the_default_steps() {
    let f = fixture("steps-broken", "yolo");
    let config = "[providers.c]\nkind='claude-code'\n";
    std::fs::write(f.team.global.join("config.toml"), config).unwrap();
    let spec = "name='x'\nprovider='c'\nmodel='x'\npolicy='yolo'\ntools=['read']\n";
    std::fs::write(f.team.global.join("bots/x.toml"), spec).unwrap();
    std::fs::write(f.team.global.join(FILE), "{").unwrap();
    loops(&f, "x", 200);
    let mut handle = Session::from_team(f.team.clone(), "x").unwrap().spawn();
    let events = say(&mut handle, "go").await;
    assert!(stopped(&events, "after 200 tool steps"), "{events:#?}");
    assert_eq!(f.script.requests("x").len(), 200);
}
