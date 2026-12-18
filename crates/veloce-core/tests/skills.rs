//! Skills: index, loading, versions and reflection.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use futures::stream;
use serde_json::{Value, json};
use veloce_core::{Handle, MemoryStore, Session, Team};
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

/// The user texts of a request, parts told apart.
fn user_parts(request: &Request) -> Vec<Vec<String>> {
    request
        .messages
        .iter()
        .filter(|m| m.role == veloce_proto::Role::User)
        .map(|m| {
            m.content
                .iter()
                .filter_map(|p| match p {
                    ContentPart::Text { text } => Some(text.clone()),
                    _ => None,
                })
                .collect()
        })
        .collect()
}

#[tokio::test]
async fn a_slash_skill_is_told_to_the_model_only() {
    let (team, script) = team("slash", "");
    let dir = team.skills().project.unwrap().join("skills/deploy");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("SKILL.md"), "---\ndescription: Ship\n---\nSteps").unwrap();
    let line = |name: &str| {
        format!("The user asks you to follow the skill `{name}`: load it with skill_load first.")
    };
    let mut handle = Session::from_team(team, "a").unwrap().spawn();
    say(&mut handle, "/deploy to prod").await;
    say(&mut handle, "/deployment is not one").await;
    say(&mut handle, "see /deploy later").await;
    say(&mut handle, "/veloce-basics").await;
    say(&mut handle, "/nothing").await;
    say(&mut handle, "/").await;

    let requests = script.requests.lock().unwrap().clone();
    let last = user_parts(requests.last().unwrap());
    let expected: Vec<Vec<String>> = vec![
        vec!["/deploy to prod".into(), line("deploy")],
        vec!["/deployment is not one".into()],
        vec!["see /deploy later".into()],
        vec!["/veloce-basics".into(), line("veloce-basics")],
        vec!["/nothing".into()],
        vec!["/".into()],
    ];
    assert_eq!(last, expected);
    // Each send of the history gives the model the same thing.
    let first = user_parts(&requests[0]);
    assert_eq!(first, expected[..1]);
    let second = user_parts(&requests[1]);
    assert_eq!(second[..2], expected[..2]);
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

/// The scopes offered by `tool` in a request.
fn scopes(request: &Request, tool: &str) -> Value {
    let tool = request.tools.iter().find(|t| t.name == tool).unwrap();
    tool.schema["properties"]["scope"]["enum"].clone()
}

fn errors(request: &Request) -> Vec<String> {
    let parts = request.messages.iter().flat_map(|m| &m.content);
    parts
        .filter_map(|p| match p {
            ContentPart::ToolResult {
                content, is_error, ..
            } if *is_error => Some(content.clone()),
            _ => None,
        })
        .collect()
}

/// A team whose bot `a` also has a memory, and can ask `b`.
fn learners(test: &str, folder: bool) -> (Team, Script) {
    let (mut team, script) = team(test, "");
    for (name, model) in [("a", "m"), ("b", "other")] {
        let spec = format!(
            "name='{name}'\nprovider='s'\nmodel='{model}'\nlight_model='light'\n\
             tools=['ask','memory','skills']\n"
        );
        std::fs::write(team.global.join(format!("bots/{name}.toml")), spec).unwrap();
    }
    if !folder {
        team.folder = None;
    }
    (team, script)
}

#[tokio::test]
async fn only_the_scopes_of_the_folder_are_offered() {
    for folder in [true, false] {
        let (team, script) = learners(&format!("scopes-{folder}"), folder);
        script
            .calls
            .lock()
            .unwrap()
            .push_back(("ask", json!({"bot": "b", "question": "hi"})));
        let mut handle = Session::from_team(team, "a").unwrap().spawn();
        say(&mut handle, "go").await;
        let (memory, skill) = if folder {
            (
                json!(["me", "project", "global"]),
                json!(["project", "global"]),
            )
        } else {
            (json!(["me", "global"]), json!(["global"]))
        };
        let requests = script.requests.lock().unwrap().clone();
        // The bot of the conversation, then the one it consults.
        for model in ["m", "other"] {
            let request = requests.iter().find(|r| r.model == model).unwrap();
            assert_eq!(scopes(request, "memory_save"), memory, "{model}");
            assert_eq!(scopes(request, "skill_write"), skill, "{model}");
            let write = request.tools.iter().find(|t| t.name == "skill_write");
            assert!(write.unwrap().description.contains("`veloce-` prefix"));
        }
    }
}

#[tokio::test]
async fn without_a_folder_a_project_scope_is_refused_and_never_widened() {
    let (team, script) = learners("no-folder", false);
    let reserved = json!({"name": "veloce-deploy", "description": "d", "content": "c"});
    let mut projected = skill("x");
    projected["scope"] = json!("project");
    script.calls.lock().unwrap().extend([
        (
            "memory_save",
            json!({"text": "widened", "scope": "project"}),
        ),
        ("skill_write", projected),
        ("skill_write", reserved),
        ("memory_save", json!({"text": "private fact"})),
    ]);
    let mut handle = Session::from_team(team.clone(), "a").unwrap().spawn();
    say(&mut handle, "go").await;

    let request = script.requests.lock().unwrap().last().unwrap().clone();
    let errors = errors(&request);
    assert_eq!(errors.len(), 3, "{errors:?}");
    assert!(errors[0].starts_with("scope unavailable here"));
    assert_eq!(errors[1], "no project folder here");
    assert!(errors[2].contains("veloce-"));
    assert!(team.skills().list().iter().all(|s| s.core));
    let store = team.store.clone().unwrap();
    let saved = store.list(&team.scopes("a")).unwrap();
    assert_eq!(saved.len(), 1);
    assert_eq!(
        (&*saved[0].scope, &*saved[0].text),
        ("bot:a", "private fact")
    );
    assert!(store.list(&team.scopes("b")).unwrap().is_empty());

    // A skill that names no scope is still written, for every project.
    script
        .calls
        .lock()
        .unwrap()
        .push_back(("skill_write", skill("y")));
    say(&mut handle, "again").await;
    assert!(!team.skills().find("deploy").unwrap().project);
}

#[tokio::test]
async fn a_reflection_without_a_folder_records_a_memory() {
    let (mut team, script) = team("lesson", "");
    let spec = "name='a'\nprovider='s'\nmodel='m'\nlight_model='light'\ntools=['memory']\n\
                reflect_every=1\n";
    std::fs::write(team.global.join("bots/a.toml"), spec).unwrap();
    team.folder = None;
    script
        .lessons
        .lock()
        .unwrap()
        .push_back(("memory_save", json!({"text": "likes tea"})));
    let mut handle = Session::from_team(team.clone(), "a").unwrap().spawn();
    let events = say(&mut handle, "I like tea").await;

    assert!(events.iter().any(|e| matches!(e, Event::Learned { .. })));
    let saved = team.store.clone().unwrap().list(&team.scopes("a")).unwrap();
    assert_eq!((&*saved[0].scope, &*saved[0].text), ("bot:a", "likes tea"));
    let requests = script.requests.lock().unwrap().clone();
    let lesson = requests.iter().find(|r| r.model == "light").unwrap();
    assert_eq!(scopes(lesson, "memory_save"), json!(["me", "global"]));
}
