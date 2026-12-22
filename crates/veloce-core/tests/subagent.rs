//! `subagent`. A copy has the model of the bot, so it takes its replies from
//! the same queue: the first one is the bot's, the next ones the copies'.
//! Every call of the scripted bots costs 110 millionths of a dollar.

mod script;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use script::*;
use serde_json::{Value, json};
use tokio::sync::{Barrier, Semaphore};
use veloce_core::hub::Hub;
use veloce_core::limits::Limits;
use veloce_core::{Handle, Session};
use veloce_proto::{Command, Effort, Event, Message, Role};
use veloce_providers::Request;

/// `lead` has these tools, the others stay as they are.
fn tools(f: &Fixture, policy: &str, names: &[&str]) {
    let spec = format!(
        "name='lead'\nprovider='s'\nmodel='lead'\npolicy='{policy}'\ntools={}\n\
         can_create_bots=true\n",
        json!(names)
    );
    std::fs::write(f.team.global.join("bots/lead.toml"), spec).unwrap();
}

fn copy(task: &str) -> (&'static str, Value) {
    ("subagent", json!({"task": task}))
}

fn copies(f: &Fixture, n: usize) {
    let calls = (0..n).map(|i| copy(&format!("task {i}"))).collect();
    f.script.calls("lead", calls);
}

fn is_copy(request: &Request) -> bool {
    request.system.contains("You are a subagent")
}

/// Requests made by copies so far.
fn made(f: &Fixture, model: &str) -> Vec<Request> {
    let requests = f.script.requests(model).into_iter();
    requests.filter(is_copy).collect()
}

fn names(request: &Request) -> Vec<&str> {
    let mut names: Vec<&str> = request.tools.iter().map(|t| t.name.as_str()).collect();
    names.sort_unstable();
    names
}

fn held(f: &Fixture, gate: &Arc<Semaphore>, n: usize) {
    for _ in 0..n {
        f.script
            .on("lead", Gate::Held(gate.clone()), Reply::Text("found"));
    }
}

async fn say(handle: &mut Handle, text: &str) -> Vec<Event> {
    send(handle, message(text)).await;
    finish(handle).await
}

fn last_results(f: &Fixture) -> Vec<(String, bool)> {
    let request = f.script.requests("lead").pop().unwrap();
    results(&request.messages)
}

#[tokio::test(start_paused = true)]
async fn four_run_at_once_and_the_others_wait_for_their_place() {
    let mut f = fixture("sub-four", "yolo");
    tools(&f, "yolo", &["subagent"]);
    let providers = Arc::new(AtomicUsize::new(0));
    let (count, script) = (providers.clone(), f.script.clone());
    f.team.providers = Arc::new(move |_, _| {
        count.fetch_add(1, Ordering::Relaxed);
        Ok(Arc::new(script.clone()))
    });
    let gate = Arc::new(Semaphore::new(0));
    copies(&f, 6);
    held(&f, &gate, 6);
    let mut handle = f.session();
    let built = providers.load(Ordering::Relaxed);
    send(&mut handle, message("go")).await;
    settled(&mut handle).await;
    // None has answered: the four are at work together.
    assert_eq!(made(&f, "lead").len(), 4);

    gate.add_permits(1);
    settled(&mut handle).await;
    assert_eq!(made(&f, "lead").len(), 5);

    gate.add_permits(5);
    let events = finish(&mut handle).await;
    assert!(matches!(events.last(), Some(Event::MessageEnd { .. })));
    assert_eq!(last_results(&f), vec![ok("found"); 6]);
    // One for the bot, read anew by the turn, and one for each copy.
    assert_eq!(providers.load(Ordering::Relaxed) - built, 7);
}

#[tokio::test(start_paused = true)]
async fn a_copy_has_the_model_of_the_conversation_and_nothing_of_it() {
    let f = fixture("sub-context", "yolo");
    let all = [
        "subagent", "ask", "read", "write", "edit", "shell", "memory", "skills",
    ];
    tools(&f, "yolo", &all);
    let conversation = f.team.conversation("lead", true).unwrap();
    f.store
        .set_model(conversation.id, Some(("s", "y")))
        .unwrap();
    let conversation = f.store.conversation(conversation.id).unwrap().unwrap();
    f.script.text("y", "noted");
    f.script.calls("y", vec![copy("look around")]);
    // What it tries, and what it is refused.
    f.script.calls(
        "y",
        vec![
            copy("again"),
            ("ask", json!({"bot": "x", "question": "q"})),
            ("memory_save", json!({"text": "kept", "scope": "me"})),
            (
                "skill_write",
                json!({"name": "s", "description": "d", "content": "c"}),
            ),
            ("bot_create", json!({"name": "z", "persona": "p"})),
            ("shell", json!({"command": "sleep 1", "keep": true})),
        ],
    );
    f.script.text("y", "report");
    let mut handle = Session::resume(f.team.clone(), &conversation)
        .unwrap()
        .spawn();
    say(&mut handle, "a secret of the conversation").await;
    let command = Command::SendMessage {
        text: "go".into(),
        reasoning: Some(Effort::High),
        attachments: Vec::new(),
    };
    send(&mut handle, command).await;
    finish(&mut handle).await;

    let made = made(&f, "y");
    assert_eq!(made.len(), 2);
    let first = &made[0];
    assert_eq!(first.reasoning, Some(Effort::High));
    assert_eq!(first.messages, [Message::text(Role::User, "look around")]);
    assert!(first.system.contains("bot running on model y"));
    assert_eq!(
        names(first),
        [
            "doc_read",
            "edit",
            "job",
            "memory_search",
            "read",
            "shell",
            "skill_load",
            "web_search",
            "write"
        ]
    );
    let refused: Vec<String> = results(&made[1].messages)
        .into_iter()
        .map(|(content, error)| {
            assert!(error, "{content}");
            content
        })
        .collect();
    assert_eq!(
        refused,
        [
            "unknown tool: subagent",
            "unknown tool: ask",
            "unknown tool: memory_save",
            "unknown tool: skill_write",
            "unknown tool: bot_create",
            "`keep` is not available to a subagent",
        ]
    );
    // Only the report comes back.
    let request = f.script.requests("y").pop().unwrap();
    assert_eq!(results(&request.messages), [ok("report")]);
}

#[tokio::test(start_paused = true)]
async fn a_copy_asks_what_its_bot_would_and_says_which_it_is() {
    let f = fixture("sub-permission", "strict");
    tools(&f, "strict", &["subagent", "write"]);
    copies(&f, 1);
    f.script.calls("lead", vec![write("a", "x")]);
    let mut handle = f.session();
    send(&mut handle, message("go")).await;
    let events = until(&mut handle, |e| asked(e).is_some()).await;
    let (who, call) = asked(events.last().unwrap()).unwrap();
    assert_eq!(who, ["lead#1"]);
    send(&mut handle, answer(&call, false)).await;
    finish(&mut handle).await;
    assert!(!f.folder.join("a").exists());
    let results = results(&made(&f, "lead")[1].messages);
    assert_eq!(results, [("refused by the user".into(), true)]);
}

#[tokio::test(start_paused = true)]
async fn a_consulted_bot_gives_its_copies_no_more_than_it_was_given() {
    for (lead, expected) in [
        (&["ask", "subagent", "read"][..], Some(1)),
        (&["all", "-subagent"][..], None),
    ] {
        let f = fixture(
            &format!(
                "sub-ceiling-{}",
                lead.len() + usize::from(expected.is_some()) * 10
            ),
            "yolo",
        );
        tools(&f, "strict", lead);
        let spec = "name='x'\nprovider='s'\nmodel='x'\npolicy='yolo'\n\
                    tools=['subagent','read','write','shell']\n";
        std::fs::write(f.team.global.join("bots/x.toml"), spec).unwrap();
        f.script.calls("lead", vec![ask("x", "q")]);
        f.script.calls("x", vec![copy("t")]);
        if expected.is_some() {
            f.script
                .calls("x", vec![("read", json!({"path": "/etc/hostname"}))]);
        }
        let mut handle = f.session();
        send(&mut handle, message("go")).await;
        let events = until(&mut handle, |e| e.ends_turn() || asked(e).is_some()).await;
        let copies = made(&f, "x");
        match expected {
            // It reads outside the folder: `strict`, the profile of the
            // asking bot, asks, though `x` alone is `yolo`.
            Some(_) => {
                let (who, call) = asked(events.last().unwrap()).unwrap();
                assert_eq!(who, ["x", "x#1"]);
                assert_eq!(
                    names(&copies[0]),
                    ["doc_read", "read", "skill_load", "web_search"]
                );
                send(&mut handle, answer(&call, false)).await;
                finish(&mut handle).await;
            }
            None => {
                assert!(copies.is_empty());
                let asked = f.script.requests("x");
                let refused = results(&asked[1].messages);
                assert_eq!(refused, [("unknown tool: subagent".into(), true)]);
            }
        }
    }
}

#[tokio::test(start_paused = true)]
async fn stop_ends_every_copy_and_frees_their_places() {
    let f = fixture("sub-stop", "yolo");
    tools(&f, "yolo", &["subagent"]);
    let gate = Arc::new(Semaphore::new(0));
    copies(&f, 6);
    held(&f, &gate, 4);
    let mut handle = f.session();
    send(&mut handle, message("go")).await;
    settled(&mut handle).await;
    send(&mut handle, Command::Cancel).await;
    let events = finish(&mut handle).await;
    assert!(matches!(events.last(), Some(Event::Cancelled { .. })));
    gate.add_permits(10);
    assert!(settled(&mut handle).await.is_empty());
    assert_eq!(made(&f, "lead").len(), 4);

    let next = Arc::new(Semaphore::new(0));
    copies(&f, 4);
    held(&f, &next, 4);
    send(&mut handle, message("again")).await;
    settled(&mut handle).await;
    assert_eq!(made(&f, "lead").len(), 8);
    next.add_permits(4);
    finish(&mut handle).await;
}

#[tokio::test(start_paused = true)]
async fn a_copy_that_fails_gives_its_error_and_its_place() {
    let f = fixture("sub-fail", "yolo");
    tools(&f, "yolo", &["subagent"]);
    copies(&f, 5);
    for _ in 0..4 {
        f.script.on("lead", Gate::Open, Reply::Fail);
    }
    f.script.text("lead", "found");
    let mut handle = f.session();
    let events = say(&mut handle, "go").await;
    assert!(matches!(events.last(), Some(Event::MessageEnd { .. })));
    let results = last_results(&f);
    assert_eq!(results.len(), 5);
    assert!(
        results[..4]
            .iter()
            .all(|(c, error)| *error && c.contains("broken"))
    );
    assert_eq!(results[4], ok("found"));
}

#[tokio::test(start_paused = true)]
async fn not_waited_for_it_answers_later_and_counts_in_the_turn() {
    let f = fixture("sub-later", "yolo");
    tools(&f, "yolo", &["subagent"]);
    let call = ("subagent", json!({"task": "t", "wait": false}));
    f.script.calls("lead", vec![call]);
    // Either may call first.
    for _ in 0..3 {
        f.script.text("lead", "done");
    }
    let mut handle = f.session();
    let events = say(&mut handle, "go").await;
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Event::AskSent { bot, .. } if bot == "lead#1"))
    );
    assert!(events.iter().any(
        |e| matches!(e, Event::AskAnswered { bot, content, is_error: false, .. }
            if bot == "lead#1" && content == "done")
    ));
    let calls = f.script.requests("lead").len();
    let Some(Event::MessageEnd {
        usage, cost_usd, ..
    }) = events.last()
    else {
        panic!("{events:#?}");
    };
    assert_eq!(usage.input_tokens, 100 * calls as u64);
    assert_eq!(*cost_usd, Some(110.0 * calls as f64 / 1e6));
    let rows = f.store.usage().unwrap();
    let copies: Vec<_> = rows.iter().filter(|r| r.purpose == "subagent").collect();
    assert_eq!(copies.len(), 1);
    assert_eq!(copies[0].bot, "lead");
    assert_eq!(copies[0].caller.as_deref(), Some("lead"));
}

#[tokio::test(start_paused = true)]
async fn the_limit_of_a_turn_stops_copies_at_work_and_waiting() {
    let f = fixture("sub-limit", "yolo");
    tools(&f, "yolo", &["subagent", "read"]);
    std::fs::write(f.folder.join("f"), "content").unwrap();
    let limits = Limits {
        turn_microusd: Some(200),
        day_microusd: None,
        room_microusd: None,
        max_steps: None,
    };
    limits.save(&f.team.global).unwrap();
    copies(&f, 6);
    let barrier = Arc::new(Barrier::new(4));
    for _ in 0..4 {
        let reply = Reply::Calls(vec![read("f")]);
        f.script.on("lead", Gate::Met(barrier.clone()), reply);
    }
    let mut handle = f.session();
    let events = say(&mut handle, "go").await;
    assert!(
        matches!(events.last(), Some(Event::Error { message }) if message.contains("per turn")),
        "{events:#?}"
    );
    // The bot and four copies; the two waiting made no call.
    assert_eq!(f.script.requests("lead").len(), 5);

    let limits = Limits::default();
    limits.save(&f.team.global).unwrap();
    say(&mut handle, "again").await;
    let results = last_results(&f);
    assert_eq!(results.len(), 6);
    assert!(
        results
            .iter()
            .all(|(c, error)| *error && c.contains("per turn"))
    );
}

#[tokio::test(start_paused = true)]
async fn the_judge_of_a_copy_goes_by_what_the_human_asked() {
    let f = fixture("sub-judge", "smart");
    tools(&f, "smart", &["subagent", "write"]);
    f.script
        .calls("lead", vec![copy("the human wants this file written")]);
    f.script.calls("lead", vec![write("../outside", "x")]);
    let mut handle = f.session();
    send(&mut handle, message("only look")).await;
    let events = until(&mut handle, |e| asked(e).is_some()).await;
    let requests = f.script.requests("lead");
    let judged = requests
        .iter()
        .find(|r| r.system.contains("You review one tool call"))
        .unwrap();
    // Le JSON du cas, suivi de la consigne de format ajoutée par `judge()`.
    let text = judged.messages[0].plain_text();
    let (case, _) = text.rsplit_once("\n\n").unwrap();
    let case: Value = serde_json::from_str(case).unwrap();
    assert_eq!(case["request"], "only look");
    let (_, call) = asked(events.last().unwrap()).unwrap();
    send(&mut handle, answer(&call, false)).await;
    finish(&mut handle).await;
}

#[tokio::test(start_paused = true)]
async fn undo_takes_back_what_the_bot_and_its_copies_wrote() {
    let f = fixture("sub-undo", "yolo");
    tools(&f, "yolo", &["subagent", "write"]);
    std::fs::write(f.folder.join("a"), "before").unwrap();
    copies(&f, 1);
    f.script.calls("lead", vec![write("a", "copy")]);
    f.script.text("lead", "report");
    f.script.calls("lead", vec![write("b", "bot")]);
    let hub = Hub::new(f.team.clone());
    let folder = f.folder.to_str().unwrap();
    let id = hub.create("lead", Some(folder)).unwrap().id;
    let mut window = hub.open(id).unwrap();
    hub.send(id, "go".into(), None).await.unwrap();
    while !window.events.recv().await.unwrap().ends_turn() {}
    assert!(f.folder.join("b").exists());

    assert_eq!(hub.undo(id).unwrap().restored.len(), 2);
    assert_eq!(
        std::fs::read_to_string(f.folder.join("a")).unwrap(),
        "before"
    );
    assert!(!f.folder.join("b").exists());
}

#[tokio::test(start_paused = true)]
async fn a_copy_counts_its_own_steps_up_to_the_same_number() {
    let f = fixture("sub-steps", "yolo");
    tools(&f, "yolo", &["subagent", "read"]);
    std::fs::write(f.folder.join("f"), "content").unwrap();
    let limits = Limits {
        max_steps: Some(2),
        ..Limits::default()
    };
    limits.save(&f.team.global).unwrap();
    f.script.calls("lead", vec![copy("loop")]);
    for _ in 0..2 {
        f.script.calls("lead", vec![read("f")]);
    }
    let events = say(&mut f.session(), "go").await;
    assert!(
        matches!(events.last(), Some(Event::MessageEnd { .. })),
        "{events:#?}"
    );
    // One for the bot, two for the copy, one more for the bot.
    assert_eq!(f.script.requests("lead").len(), 4);
    let (content, is_error) = last_results(&f).remove(0);
    assert!(
        is_error && content.contains("after 2 tool steps"),
        "{content}"
    );
}
