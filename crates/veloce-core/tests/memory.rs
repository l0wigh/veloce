//! Kept conversations, compaction and memories.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use futures::stream;
use serde_json::{Value, json};
use veloce_core::{Handle, Session, Store, Team};
use veloce_proto::{Command, ContentPart, Event, Message, Role, ToolCall};
use veloce_providers::{Chunk, ChunkStream, Provider, Request};

#[derive(Clone, Default)]
struct Script {
    /// `(tool, arguments)` to call before answering.
    calls: Arc<Mutex<VecDeque<(&'static str, Value)>>>,
    requests: Arc<Mutex<Vec<Request>>>,
}

impl Provider for Script {
    fn stream(&self, request: Request) -> ChunkStream {
        let summarizing = request.model == "light";
        self.requests.lock().unwrap().push(request);
        let call = if summarizing {
            None
        } else {
            self.calls.lock().unwrap().pop_front()
        };
        let chunk = match call {
            Some((name, arguments)) => Chunk::ToolCall(ToolCall {
                id: "c".into(),
                name: name.into(),
                arguments,
            }),
            None if summarizing => Chunk::Text("facts: see #1".into()),
            None => Chunk::Text("ok".into()),
        };
        let done = Chunk::Done {
            usage: Default::default(),
            stop_reason: None,
        };
        Box::pin(stream::iter([Ok(chunk), Ok(done)]))
    }
}

fn team(test: &str, extra: &str) -> (Team, Script) {
    let root = std::env::temp_dir().join(format!("veloce-mem-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let home = root.join("home");
    std::fs::create_dir_all(home.join("bots")).unwrap();
    std::fs::create_dir_all(root.join("ws")).unwrap();
    std::fs::write(home.join("config.toml"), "[providers.s]\nkind='mock'\n").unwrap();
    let spec = format!("name='a'\nprovider='s'\nmodel='m'\nlight_model='light'\n{extra}");
    std::fs::write(home.join("bots/a.toml"), spec).unwrap();
    let script = Script::default();
    let shared = script.clone();
    let folder = root.join("ws").canonicalize().unwrap();
    let mut team = Team::new(home, None, Some(folder));
    team.attachments = veloce_core::Attachments::new(root.join("cache"));
    team.providers = Arc::new(move |_, _| Ok(Arc::new(shared.clone())));
    team.open_store().unwrap();
    (team, script)
}

fn session(team: &Team) -> Handle {
    Session::from_team(team.clone(), "a").unwrap().spawn()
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

/// One message in a session closed afterwards, like a run of the CLI.
async fn once(team: &Team, text: &str) {
    let mut handle = session(team);
    say(&mut handle, text).await;
    let Handle {
        commands,
        mut events,
    } = handle;
    drop(commands);
    while events.recv().await.is_some() {}
}

fn texts(request: &Request) -> Vec<String> {
    request.messages.iter().map(|m| m.plain_text()).collect()
}

fn last_result(request: &Request) -> String {
    request
        .messages
        .iter()
        .flat_map(|m| &m.content)
        .filter_map(|p| match p {
            ContentPart::ToolResult { content, .. } => Some(content.clone()),
            _ => None,
        })
        .next_back()
        .unwrap()
}

#[tokio::test]
async fn a_conversation_survives_a_restart() {
    let (team, script) = team("restart", "");
    once(&team, "my name is Ada").await;
    once(&team, "who am I?").await;
    let requests = script.requests.lock().unwrap().clone();
    assert_eq!(texts(&requests[1]), ["my name is Ada", "ok", "who am I?"]);

    team.conversation("a", true).unwrap();
    once(&team, "again").await;
    let requests = script.requests.lock().unwrap().clone();
    assert_eq!(texts(&requests[2]), ["again"]);
}

#[tokio::test]
async fn compaction_then_recall_returns_the_exact_detail() {
    let (team, script) = team("compact", "context_window=600\n");
    let mut handle = session(&team);
    say(&mut handle, "the code is ZX-4471").await;
    let filler = "filler ".repeat(60);
    let mut compacted = false;
    for _ in 0..8 {
        let events = say(&mut handle, &filler).await;
        compacted |= events.iter().any(|e| matches!(e, Event::Compacted { .. }));
    }
    assert!(compacted);

    script
        .calls
        .lock()
        .unwrap()
        .push_back(("recall", json!({"query": "code ZX"})));
    say(&mut handle, "what was the code?").await;
    let requests = script.requests.lock().unwrap().clone();
    let last = requests.last().unwrap();
    assert!(texts(last)[0].contains("facts: see #1"));
    assert!(last.messages.len() < 12);
    assert!(last.tools.iter().any(|t| t.name == "recall"));
    assert!(last_result(last).contains("ZX-4471"));
}

#[tokio::test]
async fn old_big_results_are_pruned_but_recoverable() {
    let (team, script) = team("prune", "tools=['read']\n");
    std::fs::write(
        team.folder.clone().unwrap().join("big"),
        "record ".repeat(600),
    )
    .unwrap();
    script
        .calls
        .lock()
        .unwrap()
        .push_back(("read", json!({"path": "big"})));
    let mut handle = session(&team);
    for text in ["read it", "one", "two", "three"] {
        say(&mut handle, text).await;
    }
    let requests = script.requests.lock().unwrap().clone();
    let stub = last_result(requests.last().unwrap());
    assert!(stub.starts_with("[tool_result #"), "{stub}");

    let id: i64 = stub[14..stub.find(',').unwrap()].parse().unwrap();
    script
        .calls
        .lock()
        .unwrap()
        .push_back(("recall", json!({"id": id})));
    say(&mut handle, "read again").await;
    let requests = script.requests.lock().unwrap().clone();
    assert!(last_result(requests.last().unwrap()).contains("record record"));
}

#[tokio::test]
async fn pinned_memories_reach_later_conversations() {
    let (team, script) = team("pinned", "tools=['memory']\n");
    let save = json!({"text": "prefers short answers", "scope": "me", "pinned": true});
    script
        .calls
        .lock()
        .unwrap()
        .push_back(("memory_save", save));
    once(&team, "remember this").await;
    once(&team, "hello").await;
    let requests = script.requests.lock().unwrap().clone();
    assert!(!requests[0].system.contains("prefers"));
    assert!(
        requests
            .last()
            .unwrap()
            .system
            .contains("- prefers short answers")
    );
}

/// A global memory influences every project: it asks for a validation.
#[tokio::test]
async fn writing_global_memory_asks_first() {
    let (team, script) = team("global", "tools=['memory']\n");
    let save = json!({"text": "x", "scope": "global"});
    script
        .calls
        .lock()
        .unwrap()
        .push_back(("memory_save", save));
    let mut handle = session(&team);
    let command = Command::SendMessage {
        attachments: Vec::new(),
        text: "go".into(),
        reasoning: None,
    };
    handle.commands.send(command).await.unwrap();
    loop {
        match handle.events.recv().await.unwrap() {
            Event::PermissionAsked { call_id, .. } => {
                let answer = Command::Permission {
                    call_id,
                    allow: false,
                };
                handle.commands.send(answer).await.unwrap();
                break;
            }
            event => assert!(!event.ends_turn(), "no permission request"),
        }
    }
}

#[tokio::test]
async fn a_conversation_cannot_be_opened_twice() {
    let (team, _) = team("twice", "");
    let _first = session(&team);
    let second = Session::from_team(team.clone(), "a");
    assert!(
        second.is_err_and(|e| matches!(e, veloce_core::config::ConfigError::ConversationBusy(_)))
    );
    // Another conversation remains possible.
    let other = team.conversation("a", true).unwrap();
    assert!(Session::resume(team, &other).is_ok());
}

#[tokio::test]
async fn two_open_sessions_of_a_bot_never_share_messages() {
    let (team, script) = team("parallel", "");
    let mut first = session(&team);
    say(&mut first, "one").await;
    // The latest conversation is taken: it cannot be joined.
    assert!(Session::from_team(team.clone(), "a").is_err());
    let other = team.conversation("a", true).unwrap();
    let mut second = Session::resume(team, &other).unwrap().spawn();
    say(&mut second, "two").await;
    say(&mut first, "three").await;
    say(&mut second, "four").await;
    let requests = script.requests.lock().unwrap().clone();
    assert_eq!(texts(&requests[2]), ["one", "ok", "three"]);
    assert_eq!(texts(&requests[3]), ["two", "ok", "four"]);
}

#[tokio::test]
async fn without_a_folder_the_default_one_is_used() {
    let (mut team, script) = team("nofolder", "tools=['read','shell']\n");
    let default = team.global.parent().unwrap().join("fallback");
    let config = format!(
        "default_folder='{}'\n[providers.s]\nkind='mock'\n",
        default.display()
    );
    std::fs::write(team.global.join("config.toml"), config).unwrap();
    team.folder = None;
    once(&team, "hello").await;
    let requests = script.requests.lock().unwrap().clone();
    let tools: Vec<&str> = requests[0].tools.iter().map(|t| t.name.as_str()).collect();
    // An old list: `subagent` and `web_search` came after it.
    assert_eq!(
        tools,
        [
            "read",
            "shell",
            "web_search",
            "doc_read",
            "skill_load",
            "subagent",
            "show_image",
            "show_html",
            "send_file",
            "job",
            "cron",
            "ask_user"
        ]
    );
    let real = default.canonicalize().unwrap();
    assert!(requests[0].system.contains(&real.display().to_string()));
}

#[test]
fn a_default_folder_that_is_too_broad_is_refused() {
    let (team, _) = team("broad", "");
    for folder in ["/", "~", "relative", team.global.to_str().unwrap()] {
        let config = format!("default_folder='{folder}'\n");
        std::fs::write(team.global.join("config.toml"), config).unwrap();
        assert!(team.config().unwrap().default_folder().is_err(), "{folder}");
    }
}

#[test]
fn conversations_from_the_first_layout_are_kept() {
    let (team, _) = team("migrate", "");
    let folder = team.folder_name().unwrap();
    let store = team.store.clone().unwrap();
    let message = Message::text(Role::User, "old");
    store.append(&format!("chat:{folder}:a"), &message).unwrap();

    let reopened = Store::open(&team.global.join("veloce.db")).unwrap();
    let found = reopened.latest("a", Some(&folder)).unwrap().unwrap();
    assert!(!found.title.is_empty());
    let (_, messages) = reopened.load(&format!("chat#{}", found.id)).unwrap();
    assert_eq!(messages[0].1, message);
}

/// A lead delegates: the developer writes in the same folder, asks the human
/// for permission, and keeps the memory of earlier requests.
#[tokio::test]
async fn a_delegated_bot_works_in_the_folder_and_reaches_the_user() {
    let (team, script) = team("lead", "tools=['ask','write','shell']\n");
    let dev = "name='dev'\nprovider='s'\nmodel='d'\ntools=['write','shell']\n";
    std::fs::write(team.global.join("bots/dev.toml"), dev).unwrap();
    let ask = |q: &str| ("ask", json!({"bot": "dev", "question": q}));
    script.calls.lock().unwrap().extend([
        ask("write f"),
        ("write", json!({"path": "f", "content": "x"})),
        ("shell", json!({"command": "rm f"})),
    ]);

    let mut handle = session(&team);
    let command = Command::SendMessage {
        attachments: Vec::new(),
        text: "go".into(),
        reasoning: None,
    };
    handle.commands.send(command).await.unwrap();
    let mut asked = false;
    loop {
        let event = handle.events.recv().await.unwrap();
        if let Event::Delegated { bot, event, .. } = &event
            && let Event::PermissionAsked { call_id, .. } = event.as_ref()
        {
            assert_eq!(bot, "dev");
            asked = true;
            let answer = Command::Permission {
                call_id: call_id.clone(),
                allow: false,
            };
            handle.commands.send(answer).await.unwrap();
        }
        if event.ends_turn() {
            break;
        }
    }
    assert!(asked);
    assert!(team.folder.as_ref().unwrap().join("f").exists());

    script.calls.lock().unwrap().push_back(ask("and then?"));
    say(&mut handle, "next").await;
    let requests = script.requests.lock().unwrap().clone();
    let second = requests.iter().rfind(|r| r.model == "d").unwrap();
    assert_eq!(texts(second)[0], "a: write f");
}

/// The answers to `calls`, made one after the other by a bot with `tools`.
async fn answers(test: &str, tools: &str, calls: &[(&'static str, Value)]) -> Vec<String> {
    let (team, script) = team(test, tools);
    let mut answers = Vec::new();
    for (name, args) in calls {
        script.calls.lock().unwrap().push_back((name, args.clone()));
        once(&team, "go").await;
        let requests = script.requests.lock().unwrap().clone();
        answers.push(last_result(requests.last().unwrap()));
    }
    answers
}

#[tokio::test]
async fn memory_save_says_what_the_prompt_leaves_out() {
    let save = |size: usize, pinned: bool| {
        let args = json!({"text": "m".repeat(size), "scope": "me", "pinned": pinned});
        ("memory_save", args)
    };
    let calls = [
        save(200, true),
        save(200, true),
        save(700, true),
        save(700, false),
        save(397, true),
    ];
    let got = answers("pinned-full", "tools=['memory']\n", &calls).await;
    assert_eq!(got[0], "saved as 1");
    assert_eq!(got[1], "saved as 2");
    assert_eq!(
        got[2],
        "saved as 3; it does not fit in the 600 bytes of pinned memories, so it is not in your \
         prompt"
    );
    assert_eq!(got[3], "saved as 4");
    // What is left holds the more recent of the two entries of 200 bytes only.
    assert_eq!(
        got[4],
        "saved as 5; older pinned memories no longer in your prompt: 1"
    );
}

#[tokio::test]
async fn skill_write_says_that_the_description_was_cut() {
    let write = |description: String| {
        let args = json!({"name": "s", "description": description, "content": "c",
                          "scope": "global"});
        ("skill_write", args)
    };
    let calls = [write("d".repeat(120)), write("d".repeat(121))];
    let got = answers("skill-cut", "tools=['skills']\npolicy='yolo'\n", &calls).await;
    assert_eq!(got[0], "version 1");
    assert_eq!(
        got[1],
        "version 2; the description was cut to 120 characters"
    );
}
