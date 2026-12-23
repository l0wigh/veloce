//! A long turn leaves old results out of what it sends, never out of the history.

use std::sync::{Arc, Mutex};

use futures::stream;
use serde_json::json;
use veloce_core::{Handle, Session, Store, Team};
use veloce_memory::chat_key;
use veloce_proto::{Command, ContentPart, Event, Message, ToolCall, Usage};
use veloce_providers::{Chunk, ChunkStream, Provider, Request};

#[derive(Default)]
struct Plan {
    /// Reads still to ask for, one per step.
    reads: u32,
    /// Text said along with each read.
    said: String,
    /// What the provider counts as the input of each call.
    input: u64,
    requests: Vec<Request>,
}

#[derive(Clone, Default)]
struct Script {
    plan: Arc<Mutex<Plan>>,
    manages: bool,
}

impl Provider for Script {
    fn stream(&self, request: Request) -> ChunkStream {
        let mut plan = self.plan.lock().unwrap();
        let light = request.model == "light";
        plan.requests.push(request);
        let mut chunks = Vec::new();
        if light {
            chunks.push(Ok(Chunk::Text("the summary".into())));
        } else if plan.reads > 0 {
            plan.reads -= 1;
            if !plan.said.is_empty() {
                chunks.push(Ok(Chunk::Text(plan.said.clone())));
            }
            chunks.push(Ok(Chunk::ToolCall(ToolCall {
                id: format!("c{}", plan.reads),
                name: "read".into(),
                arguments: json!({"path": "big.txt"}),
            })));
        } else {
            chunks.push(Ok(Chunk::Text("ok".into())));
        }
        chunks.push(Ok(Chunk::Done {
            usage: Usage {
                input_tokens: plan.input,
                output_tokens: 10,
                ..Usage::default()
            },
            stop_reason: None,
        }));
        Box::pin(stream::iter(chunks))
    }

    fn manages_context(&self) -> bool {
        self.manages
    }
}

/// Bot `a`, with `extra` settings, and a file of about 1500 tokens to read.
fn team(test: &str, extra: &str, manages: bool) -> (Team, Script, Arc<Store>) {
    let root = std::env::temp_dir().join(format!("veloce-long-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let home = root.join("home");
    std::fs::create_dir_all(home.join("bots")).unwrap();
    std::fs::create_dir_all(root.join("ws")).unwrap();
    std::fs::write(root.join("ws/big.txt"), "0123456789 line\n".repeat(380)).unwrap();
    std::fs::write(home.join("config.toml"), "[providers.s]\nkind='mock'\n").unwrap();
    let spec = format!("name='a'\nprovider='s'\nmodel='m'\ntools=['read']\n{extra}");
    std::fs::write(home.join("bots/a.toml"), spec).unwrap();
    let script = Script {
        manages,
        ..Script::default()
    };
    let shared = script.clone();
    let folder = root.join("ws").canonicalize().unwrap();
    let mut team = Team::new(home, None, Some(folder));
    team.attachments = veloce_core::Attachments::new(root.join("cache"));
    team.providers = Arc::new(move |_, _| Ok(Arc::new(shared.clone())));
    let store = team.open_store().unwrap();
    (team, script, store)
}

async fn say(handle: &mut Handle, text: &str) -> Vec<Event> {
    let command = Command::SendMessage {
        attachments: Vec::new(),
        text: text.into(),
        reasoning: None,
    };
    handle.commands.send(command).await.unwrap();
    let mut events = Vec::new();
    loop {
        let event = handle.events.recv().await.unwrap();
        let end = event.ends_turn();
        events.push(event);
        if end {
            return events;
        }
    }
}

fn parts(messages: &[Message]) -> impl Iterator<Item = &ContentPart> {
    messages.iter().flat_map(|m| &m.content)
}

fn results(messages: &[Message]) -> Vec<&str> {
    parts(messages)
        .filter_map(|p| match p {
            ContentPart::ToolResult { content, .. } => Some(content.as_str()),
            _ => None,
        })
        .collect()
}

fn size(request: &Request) -> usize {
    parts(&request.messages)
        .map(|p| serde_json::to_string(p).unwrap().len() / 4)
        .sum()
}

fn left_out(result: &str) -> bool {
    result.starts_with("[tool_result")
}

/// One turn of `reads` steps; returns the requests of the bot.
async fn turn(team: Team, script: &Script, reads: u32) -> Vec<Request> {
    script.plan.lock().unwrap().reads = reads;
    let mut handle = Session::from_team(team, "a").unwrap().spawn();
    let events = say(&mut handle, "go").await;
    assert!(
        matches!(events.last(), Some(Event::MessageEnd { .. })),
        "{events:?}"
    );
    script.plan.lock().unwrap().requests.clone()
}

#[tokio::test]
async fn a_long_turn_stays_bounded_and_stable() {
    let (team, script, store) = team("bounded", "context_window=16000\n", false);
    let id = team.conversation("a", false).unwrap().id;
    let requests = turn(team, &script, 14).await;
    assert_eq!(requests.len(), 15);

    let (mut kept, mut changed) = (0, 0);
    for (i, request) in requests.iter().enumerate() {
        assert!(size(request) <= 11_200, "step {i}: {}", size(request));
        let calls = parts(&request.messages)
            .filter(|p| matches!(p, ContentPart::ToolCall(_)))
            .count();
        let read = results(&request.messages);
        assert_eq!(calls, read.len(), "step {i}");
        assert!(read.iter().rev().take(2).all(|r| !left_out(r)), "step {i}");
        // Not archived yet: `recall` could not read them.
        assert!(!request.tools.iter().any(|t| t.name == "recall"));
        if let Some(before) = i.checked_sub(1).map(|i| &requests[i].messages) {
            if request.messages.starts_with(before) {
                kept += 1;
            } else {
                changed += 1;
            }
        }
    }
    assert!(changed >= 1 && kept > changed * 2, "{kept} {changed}");
    let last = results(&requests[14].messages);
    assert!(last[0].contains("removed to save room"), "{}", last[0]);

    let (_, saved) = store.load(&chat_key(id)).unwrap();
    let saved: Vec<Message> = saved.into_iter().map(|(_, m)| m).collect();
    let read = results(&saved);
    assert_eq!(read.len(), 14);
    assert!(read.iter().all(|r| !left_out(r) && r.len() > 2_000));
}

#[tokio::test]
async fn archived_results_are_left_out_by_their_id() {
    let (team, script, _) = team("archived", "context_window=16000\n", false);
    script.plan.lock().unwrap().reads = 4;
    let mut handle = Session::from_team(team, "a").unwrap().spawn();
    say(&mut handle, "first").await;
    script.plan.lock().unwrap().reads = 6;
    say(&mut handle, "second").await;
    let requests = script.plan.lock().unwrap().requests.clone();
    let last = requests.last().unwrap();
    assert!(results(&last.messages)[0].contains("recall(id="));
    assert!(last.tools.iter().any(|t| t.name == "recall"));
}

#[tokio::test]
async fn what_the_provider_counts_is_enough() {
    // Around 70% of the 400 000 assumed, whatever our estimate says.
    for (test, input, left) in [
        ("counted-below", 270_000, [false; 4]),
        ("counted-above", 290_000, [true, true, false, false]),
    ] {
        let (team, script, _) = team(test, "", false);
        script.plan.lock().unwrap().input = input;
        let requests = turn(team, &script, 4).await;
        let read = results(&requests[4].messages);
        assert_eq!(
            read.iter().map(|r| left_out(r)).collect::<Vec<_>>(),
            left,
            "{test}"
        );
    }
}

#[tokio::test]
async fn nothing_is_left_out_below_the_threshold_or_by_a_provider_minding_its_context() {
    for (test, extra, manages) in [
        ("below", "", false),
        ("minding", "context_window=8000\n", true),
    ] {
        let (team, script, _) = team(test, extra, manages);
        let requests = turn(team, &script, 8).await;
        for pair in requests.windows(2) {
            assert!(pair[1].messages.starts_with(&pair[0].messages), "{test}");
        }
        assert!(results(&requests[8].messages).iter().all(|r| !left_out(r)));
    }
}

#[tokio::test]
async fn the_summary_of_a_huge_turn_is_asked_within_bounds() {
    let extra = "context_window=16000\nlight_model='light'\n";
    let (team, script, store) = team("summary", extra, false);
    let id = team.conversation("a", false).unwrap().id;
    script.plan.lock().unwrap().said = "é".repeat(9_000);
    script.plan.lock().unwrap().reads = 20;
    let mut handle = Session::from_team(team, "a").unwrap().spawn();
    say(&mut handle, "first").await;
    script.plan.lock().unwrap().said = String::new();
    // The huge turn is summarised once it is no longer the latest.
    say(&mut handle, "second").await;
    let events = say(&mut handle, "third").await;
    assert!(
        matches!(events.last(), Some(Event::MessageEnd { .. })),
        "{events:?}"
    );

    let requests = script.plan.lock().unwrap().requests.clone();
    let asked: Vec<&str> = requests
        .iter()
        .filter(|r| r.model == "light")
        .map(|r| match &r.messages[0].content[0] {
            ContentPart::Text { text } => text.as_str(),
            part => panic!("{part:?}"),
        })
        .collect();
    assert!(!asked.is_empty());
    assert!(asked.iter().all(|t| t.len() <= 32_100), "{:?}", asked.len());
    let first = asked[0];
    assert!(first.contains("characters omitted"), "{first}");
    assert!(first.contains("omitted — readable with `recall`"));
    let (summary, _) = store.load(&chat_key(id)).unwrap();
    assert_eq!(summary.as_deref(), Some("the summary"));
}
