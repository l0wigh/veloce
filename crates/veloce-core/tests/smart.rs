//! `smart` profile and folder change.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use futures::stream;
use serde_json::{Value, json};
use veloce_core::hub::Hub;
use veloce_core::{Handle, Session, Team};
use veloce_proto::{Command, Event, Profile, ToolCall};
use veloce_providers::{Chunk, ChunkStream, Provider, Request};

/// The `judge` model gives the verdicts; the bot calls the planned tools.
#[derive(Clone, Default)]
struct Script {
    calls: Arc<Mutex<VecDeque<(&'static str, Value)>>>,
    verdicts: Arc<Mutex<VecDeque<&'static str>>>,
    judged: Arc<Mutex<Vec<Request>>>,
}

impl Provider for Script {
    fn stream(&self, request: Request) -> ChunkStream {
        let chunk = if request.model == "judge" {
            self.judged.lock().unwrap().push(request);
            let verdict = self.verdicts.lock().unwrap().pop_front().unwrap_or("?");
            Chunk::Text(verdict.into())
        } else if let Some((name, arguments)) = self.calls.lock().unwrap().pop_front() {
            Chunk::ToolCall(ToolCall {
                id: "c".into(),
                name: name.into(),
                arguments,
            })
        } else {
            Chunk::Text("ok".into())
        };
        let done = Chunk::Done {
            usage: Default::default(),
            stop_reason: None,
        };
        Box::pin(stream::iter([Ok(chunk), Ok(done)]))
    }
}

fn team(test: &str) -> (Team, Script) {
    let root = std::env::temp_dir().join(format!("veloce-smart-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let home = root.join("home");
    std::fs::create_dir_all(home.join("bots")).unwrap();
    std::fs::create_dir_all(root.join("ws")).unwrap();
    std::fs::create_dir_all(root.join("other")).unwrap();
    std::fs::write(home.join("config.toml"), "[providers.s]\nkind='mock'\n").unwrap();
    let spec = "name='a'\nprovider='s'\nmodel='m'\njudge_model='judge'\npolicy='smart'\n\
                tools=['write','shell']\n";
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

/// Runs a turn refusing every request, and returns the events.
async fn turn(handle: &mut Handle) -> Vec<Event> {
    let command = Command::SendMessage {
        attachments: Vec::new(),
        text: "go".into(),
        reasoning: None,
    };
    handle.commands.send(command).await.unwrap();
    let mut events = Vec::new();
    loop {
        let event = handle.events.recv().await.unwrap();
        if let Event::PermissionAsked { call_id, .. } = &event {
            let answer = Command::Permission {
                call_id: call_id.clone(),
                allow: false,
            };
            handle.commands.send(answer).await.unwrap();
        }
        let end = event.ends_turn();
        events.push(event);
        if end {
            return events;
        }
    }
}

fn asked(events: &[Event]) -> bool {
    events
        .iter()
        .any(|e| matches!(e, Event::PermissionAsked { .. }))
}

fn verdict(events: &[Event]) -> Option<bool> {
    events.iter().find_map(|e| match e {
        Event::Judged { allowed, .. } => Some(*allowed),
        _ => None,
    })
}

#[tokio::test]
async fn the_judge_allows_or_passes_the_question_on() {
    let (team, script) = team("verdicts");
    let cases = [
        (r#"ok {"allow": true, "reason": "read only"}"#, true),
        (r#"{"allow": false, "reason": "destructive"}"#, false),
        ("I do not know", false),
        (r#"{"allow": "true"}"#, false),
    ];
    let mut handle = session(&team);
    for (answer, allowed) in cases {
        script
            .calls
            .lock()
            .unwrap()
            .push_back(("shell", json!({"command": "echo hello"})));
        script.verdicts.lock().unwrap().push_back(answer);
        let events = turn(&mut handle).await;
        assert_eq!(verdict(&events), Some(allowed), "{answer}");
        assert_eq!(asked(&events), !allowed, "{answer}");
    }
    let requests = script.judged.lock().unwrap();
    assert!(requests[0].tools.is_empty());
    assert!(requests[0].messages[0].plain_text().contains("echo hello"));
}

#[tokio::test]
async fn some_requests_never_reach_the_judge() {
    let (team, script) = team("human");
    let rule = "[[rules]]\ntool='shell'\npattern='echo*'\naction='ask'\n";
    std::fs::write(team.global.join("policy.toml"), rule).unwrap();
    script.calls.lock().unwrap().extend([
        ("shell", json!({"command": "echo x"})),
        (
            "write",
            json!({"path": ".git/hooks/pre-commit", "content": "x"}),
        ),
    ]);
    let events = turn(&mut session(&team)).await;
    assert!(asked(&events));
    assert_eq!(verdict(&events), None);
    assert!(script.judged.lock().unwrap().is_empty());
}

#[tokio::test]
async fn under_auto_there_is_no_judge() {
    let (mut team, script) = team("auto");
    team.profile = Some(Profile::Auto);
    script
        .calls
        .lock()
        .unwrap()
        .push_back(("shell", json!({"command": "echo hello"})));
    let events = turn(&mut session(&team)).await;
    assert!(asked(&events));
    assert!(script.judged.lock().unwrap().is_empty());
}

#[tokio::test]
async fn the_folder_of_a_conversation_can_change() {
    let (team, _) = team("folder");
    let conversation = team.conversation("a", true).unwrap();
    let other = team.global.parent().unwrap().join("other");
    let hub = Hub::new(team.clone());
    let mut opened = hub.open(conversation.id).unwrap();

    let missing = hub
        .set_folder(conversation.id, Some("/does/not/exist"))
        .await;
    assert!(missing.is_err());

    let changed = hub
        .set_folder(conversation.id, other.to_str())
        .await
        .unwrap();
    let real = other.canonicalize().unwrap().display().to_string();
    assert_eq!(changed.folder, Some(real));
    // Open windows are notified.
    assert!(opened.events.recv().await.is_err());

    let back = hub.set_folder(conversation.id, None).await.unwrap();
    assert_eq!(back.folder, None);
}

#[test]
fn a_project_cannot_turn_on_smart_mode() {
    let (team, _) = team("project");
    let project = team.global.parent().unwrap().join("ws/.veloce");
    std::fs::create_dir_all(project.join("bots")).unwrap();
    let spec = "name='p'\nprovider='s'\nmodel='m'\npolicy='smart'\n";
    std::fs::write(project.join("bots/p.toml"), spec).unwrap();
    let config = veloce_core::Config::load(&team.global, Some(&project)).unwrap();
    assert_eq!(config.bot("p").unwrap().policy, Profile::Auto);
    assert_eq!(config.bot("a").unwrap().policy, Profile::Smart);
}

#[test]
fn a_new_bot_is_smart() {
    let (team, _) = team("default");
    std::fs::write(
        team.global.join("bots/n.toml"),
        "name='n'\nprovider='s'\nmodel='m'\n",
    )
    .unwrap();
    assert_eq!(
        team.config().unwrap().bot("n").unwrap().policy,
        Profile::Smart
    );
}
