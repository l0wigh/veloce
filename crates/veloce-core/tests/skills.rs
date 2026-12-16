//! Skills: index, loading, versions and reflection.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use futures::stream;
use serde_json::{Value, json};
use veloce_core::{Handle, Session, Team};
use veloce_proto::{Command, ContentPart, Event, Profile, ToolCall};
use veloce_providers::{Chunk, ChunkStream, Provider, Request};

#[derive(Clone, Default)]
struct Script {
    /// Calls of the bot, then those of the light model during reflection.
    calls: Arc<Mutex<VecDeque<(&'static str, Value)>>>,
    lessons: Arc<Mutex<VecDeque<(&'static str, Value)>>>,
    requests: Arc<Mutex<Vec<Request>>>,
}

impl Provider for Script {
    fn stream(&self, request: Request) -> ChunkStream {
        let queue = if request.model == "light" {
            &self.lessons
        } else {
            &self.calls
        };
        let chunk = match queue.lock().unwrap().pop_front() {
            Some((name, arguments)) => Chunk::ToolCall(ToolCall {
                id: "c".into(),
                name: name.into(),
                arguments,
            }),
            None => Chunk::Text("ok".into()),
        };
        self.requests.lock().unwrap().push(request);
        let done = Chunk::Done {
            usage: Default::default(),
            stop_reason: None,
        };
        Box::pin(stream::iter([Ok(chunk), Ok(done)]))
    }
}

fn team(test: &str, extra: &str) -> (Team, Script) {
    let root = std::env::temp_dir().join(format!("veloce-skill-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let home = root.join("home");
    std::fs::create_dir_all(home.join("bots")).unwrap();
    std::fs::create_dir_all(root.join("ws")).unwrap();
    std::fs::write(home.join("config.toml"), "[providers.s]\nkind='mock'\n").unwrap();
    let spec = format!(
        "name='a'\nprovider='s'\nmodel='m'\nlight_model='light'\ntools=['skills']\n{extra}"
    );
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

fn skill(body: &str) -> Value {
    json!({"name": "deploy", "description": "Ship the app", "content": body})
}

#[tokio::test]
async fn a_written_skill_is_indexed_then_loaded_and_can_be_rolled_back() {
    let (team, script) = team("write", "");
    script.calls.lock().unwrap().extend([
        ("skill_write", skill("step one")),
        ("skill_write", skill("step two")),
    ]);
    let mut handle = Session::from_team(team.clone(), "a").unwrap().spawn();
    say(&mut handle, "learn this").await;
    script
        .calls
        .lock()
        .unwrap()
        .push_back(("skill_load", json!({"name": "deploy"})));
    say(&mut handle, "use it").await;

    let requests = script.requests.lock().unwrap().clone();
    let last = requests.last().unwrap();
    assert!(last.system.contains("- deploy: Ship the app"));
    assert!(!last.system.contains("step two"));
    let loaded = last.messages.iter().flat_map(|m| &m.content).any(
        |p| matches!(p, ContentPart::ToolResult { content, .. } if content.contains("step two")),
    );
    assert!(loaded);

    let (skills, store) = (team.skills(), team.store.clone().unwrap());
    assert!(skills.find("deploy").unwrap().project);
    let diff = skills.diff(&store, "deploy").unwrap();
    assert!(diff.contains("-step one") && diff.contains("+step two"));
    skills.rollback(&store, "deploy", None).unwrap();
    assert!(skills.load("deploy").unwrap().contains("step one"));
}

#[tokio::test]
async fn reflection_records_a_skill_every_n_messages() {
    let (team, script) = team("reflect", "reflect_every=2\n");
    script
        .lessons
        .lock()
        .unwrap()
        .push_back(("skill_write", skill("learned")));
    let mut handle = Session::from_team(team.clone(), "a").unwrap().spawn();
    let first = say(&mut handle, "one").await;
    assert!(!first.iter().any(|e| matches!(e, Event::Learned { .. })));
    let second = say(&mut handle, "two").await;
    assert!(second.iter().any(|e| matches!(e, Event::Learned { .. })));
    assert!(team.skills().load("deploy").unwrap().contains("learned"));
}

#[tokio::test]
async fn strict_bots_need_approval_to_write_a_skill() {
    let (mut team, script) = team("strict", "");
    team.profile = Some(Profile::Strict);
    script
        .calls
        .lock()
        .unwrap()
        .push_back(("skill_write", skill("x")));
    let mut handle = Session::from_team(team.clone(), "a").unwrap().spawn();
    let events = say(&mut handle, "go").await;
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Event::PermissionAsked { .. }))
    );
    assert!(team.skills().list().iter().all(|s| s.core));
}

#[cfg(unix)]
#[test]
fn a_linked_skill_is_neither_read_nor_overwritten() {
    let (team, _) = team("link", "");
    let outside = team.global.join("secret");
    std::fs::write(&outside, "---\ndescription: s\n---\nTOKEN").unwrap();
    let skills = team.skills();
    let dir = skills.project.clone().unwrap().join("skills/leak");
    std::fs::create_dir_all(&dir).unwrap();
    std::os::unix::fs::symlink(&outside, dir.join("SKILL.md")).unwrap();
    assert!(skills.list().iter().all(|s| s.core));
    let store = team.store.clone().unwrap();
    assert!(skills.write(&store, "a", "leak", "d", "b", false).is_err());
}

/// A reflection does not announce its calls, but what one asks to write must
/// be readable before it is allowed.
#[tokio::test]
async fn a_reflection_shows_what_it_asks_to_write() {
    let (mut team, script) = team("shown", "reflect_every=1\n");
    team.profile = Some(Profile::Strict);
    script
        .lessons
        .lock()
        .unwrap()
        .push_back(("skill_write", skill("hidden step")));
    let mut handle = Session::from_team(team.clone(), "a").unwrap().spawn();
    let events = say(&mut handle, "go").await;
    let at = |wanted: fn(&Event) -> bool| events.iter().position(wanted).unwrap();
    let shown = at(|e| {
        matches!(e, Event::ToolCallRequested { call, .. }
            if call.arguments["content"] == "hidden step")
    });
    assert!(shown < at(|e| matches!(e, Event::PermissionAsked { .. })));
}
