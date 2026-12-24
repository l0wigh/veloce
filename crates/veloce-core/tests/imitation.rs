//! A bot that writes a tool call as text, which runs nothing.

mod script;

use script::*;
use veloce_proto::{ContentPart, Event, Message, Role};

fn text_of(events: &[Event]) -> String {
    let deltas = events.iter().filter_map(|e| match e {
        Event::Delta { text, .. } => Some(text.as_str()),
        _ => None,
    });
    deltas.collect()
}

fn warnings(events: &[Event]) -> usize {
    let mine = |e: &&Event| matches!(e, Event::Warning { .. });
    events.iter().filter(mine).count()
}

/// The last message is the one that says that nothing ran.
fn told(messages: &[Message]) -> bool {
    let last = messages.last().unwrap();
    last.role == Role::User && last.plain_text().contains("nothing was executed")
}

#[tokio::test(start_paused = true)]
async fn it_is_told_and_goes_on_in_the_same_turn() {
    let f = fixture("imitated", "auto");
    std::fs::write(f.folder.join("a.txt"), "real").unwrap();
    f.script.on("lead", Gate::Open, Reply::Imitated("I look."));
    f.script.calls("lead", vec![read("a.txt")]);
    f.script.text("lead", "It says real.");
    f.script.text("lead", "bye");
    let mut handle = f.session();
    send(&mut handle, message("read it")).await;
    let events = finish(&mut handle).await;
    assert!(matches!(events.last(), Some(Event::MessageEnd { .. })));
    assert_eq!(text_of(&events), "I look.\n\nIt says real.");
    assert_eq!(warnings(&events), 0);

    send(&mut handle, message("thanks")).await;
    finish(&mut handle).await;
    let requests = f.script.requests("lead");
    assert_eq!(requests.len(), 4);
    let told: Vec<bool> = requests.iter().map(|r| told(&r.messages)).collect();
    // Once, and never kept.
    assert_eq!(told, [false, true, false, false]);
    let kept = &requests[3].messages;
    assert!(!kept.iter().any(|m| m.plain_text().contains("Veloce")));
    assert!(results(kept)[0].0.contains("real"));
}

#[tokio::test(start_paused = true)]
async fn one_that_does_nothing_else_is_stopped_and_the_human_knows() {
    let f = fixture("imitated-again", "auto");
    for _ in 0..4 {
        f.script.on("lead", Gate::Open, Reply::Imitated(""));
    }
    let mut handle = f.session();
    send(&mut handle, message("read it")).await;
    let events = finish(&mut handle).await;
    assert!(matches!(events.last(), Some(Event::MessageEnd { .. })));
    assert_eq!(f.script.requests("lead").len(), 3);
    assert_eq!(warnings(&events), 1);
    assert_eq!(text_of(&events), "");
}

#[tokio::test(start_paused = true)]
async fn a_real_call_beside_it_runs_without_a_word() {
    let f = fixture("imitated-beside", "auto");
    std::fs::write(f.folder.join("a.txt"), "real").unwrap();
    f.script.on(
        "lead",
        Gate::Open,
        Reply::ImitatedThen("I look.", vec![read("a.txt")]),
    );
    f.script.text("lead", "done");
    let mut handle = f.session();
    send(&mut handle, message("read it")).await;
    let events = finish(&mut handle).await;
    let requests = f.script.requests("lead");
    assert_eq!(requests.len(), 2);
    assert!(!told(&requests[1].messages));
    assert_eq!(warnings(&events), 0);
    let kept = requests[1].messages.iter().flat_map(|m| &m.content);
    assert_eq!(
        kept.filter(|p| matches!(p, ContentPart::ToolCall(_)))
            .count(),
        1
    );
}
