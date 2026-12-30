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
    /// The light model makes all its calls in one answer.
    together: bool,
    requests: Arc<Mutex<Vec<Request>>>,
}

impl Provider for Script {
    fn stream(&self, request: Request) -> ChunkStream {
        let queue = if request.model == "light" {
            &self.lessons
        } else {
            &self.calls
        };
        let mut queue = queue.lock().unwrap();
        let all = self.together && request.model == "light";
        let count = if all { queue.len() } else { queue.len().min(1) };
        let mut chunks: Vec<_> = queue
            .drain(..count)
            .map(|(name, arguments)| {
                Ok(Chunk::ToolCall(ToolCall {
                    id: "c".into(),
                    name: name.into(),
                    arguments,
                }))
            })
            .collect();
        if chunks.is_empty() {
            chunks.push(Ok(Chunk::Text("ok".into())));
        }
        self.requests.lock().unwrap().push(request);
        let done = Chunk::Done {
            usage: Default::default(),
            stop_reason: None,
        };
        chunks.push(Ok(done));
        Box::pin(stream::iter(chunks))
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

fn lessons(script: &Script, calls: impl IntoIterator<Item = (&'static str, Value)>) {
    script.lessons.lock().unwrap().extend(calls);
}

/// The requests of the passes.
fn passes(script: &Script) -> Vec<Request> {
    let mut requests = script.requests.lock().unwrap().clone();
    requests.retain(|r| r.model == "light");
    requests
}

/// A team whose bot reflects after each message, with the skill `deploy` in the
/// folder already.
fn reviewing(test: &str) -> (Team, Script) {
    let (team, script) = team(test, "reflect_every=1\n");
    let store = team.store.clone().unwrap();
    team.skills()
        .write(&store, "a", "deploy", "Ship the app", "old steps", false)
        .unwrap();
    (team, script)
}

fn learned(events: &[Event]) -> usize {
    let learned = |e: &&Event| matches!(e, Event::Learned { .. });
    events.iter().filter(learned).count()
}

fn warned(events: &[Event]) -> bool {
    events.iter().any(|e| matches!(e, Event::Warning { .. }))
}

#[tokio::test]
async fn a_reflection_reads_a_skill_then_rewrites_it() {
    let (team, script) = reviewing("rewrite");
    lessons(
        &script,
        [
            ("skill_load", json!({"name": "deploy"})),
            ("skill_write", skill("new steps")),
        ],
    );
    let mut handle = Session::from_team(team.clone(), "a").unwrap().spawn();
    let events = say(&mut handle, "go").await;

    assert_eq!(learned(&events), 1);
    assert!(!warned(&events));
    let shown = |e: &Event| matches!(e, Event::ToolCallRequested { .. });
    assert!(!events.iter().any(shown));
    assert!(team.skills().load("deploy").unwrap().contains("new steps"));
    let passes = passes(&script);
    assert_eq!(passes.len(), 3);
    let read = passes[1].messages.iter().flat_map(|m| &m.content).any(
        |p| matches!(p, ContentPart::ToolResult { content, .. } if content.contains("old steps")),
    );
    assert!(read);
}

#[tokio::test]
async fn a_reflection_does_not_overwrite_a_skill_it_has_not_read() {
    let (mut team, script) = reviewing("unread");
    team.profile = Some(Profile::Strict);
    lessons(&script, [("skill_write", skill("blind"))]);
    let mut handle = Session::from_team(team.clone(), "a").unwrap().spawn();
    let events = say(&mut handle, "go").await;

    let asked = |e: &Event| matches!(e, Event::PermissionAsked { .. });
    assert!(!events.iter().any(asked));
    assert!(errors(&passes(&script)[1])[0].contains("read it with skill_load"));
    assert!(team.skills().load("deploy").unwrap().contains("old steps"));
}

/// Both calls in one answer: the text was written before the skill was seen.
#[tokio::test]
async fn a_skill_read_in_the_same_answer_is_not_read_yet() {
    let (mut team, mut script) = reviewing("same");
    script.together = true;
    let shared = script.clone();
    team.providers = Arc::new(move |_, _| Ok(Arc::new(shared.clone())));
    let load = ("skill_load", json!({"name": "deploy"}));
    lessons(&script, [load, ("skill_write", skill("blind"))]);
    let mut handle = Session::from_team(team.clone(), "a").unwrap().spawn();
    say(&mut handle, "go").await;

    assert!(errors(&passes(&script)[1])[0].contains("read it with skill_load"));
    assert!(team.skills().load("deploy").unwrap().contains("old steps"));
}

/// Read gives the project skill: the global one under the same name is unread.
#[tokio::test]
async fn a_reflection_does_not_overwrite_a_hidden_global_skill() {
    let (team, script) = reviewing("hidden");
    let store = team.store.clone().unwrap();
    team.skills()
        .write(&store, "a", "deploy", "d", "global steps", true)
        .unwrap();
    let mut global = skill("blind");
    global["scope"] = json!("global");
    lessons(
        &script,
        [
            ("skill_load", json!({"name": "deploy"})),
            ("skill_write", global),
        ],
    );
    let mut handle = Session::from_team(team.clone(), "a").unwrap().spawn();
    say(&mut handle, "go").await;

    assert!(errors(&passes(&script)[2])[0].contains("hidden"));
    let file = team.global.join("skills/deploy/SKILL.md");
    assert!(
        std::fs::read_to_string(file)
            .unwrap()
            .contains("global steps")
    );
}

#[tokio::test]
async fn a_reflection_writes_one_skill_at_most() {
    let (team, script) = team("one", "reflect_every=1\n");
    let second = json!({"name": "other", "description": "d", "content": "c"});
    lessons(
        &script,
        [("skill_write", skill("first")), ("skill_write", second)],
    );
    let mut handle = Session::from_team(team.clone(), "a").unwrap().spawn();
    let events = say(&mut handle, "go").await;

    assert_eq!(learned(&events), 1);
    assert!(team.skills().find("other").is_err());
    assert!(errors(&passes(&script)[2])[0].contains("one skill"));
}

#[tokio::test]
async fn a_reflection_stops_after_three_steps() {
    let (team, script) = reviewing("steps");
    lessons(
        &script,
        (0..5).map(|_| ("skill_load", json!({"name": "deploy"}))),
    );
    let mut handle = Session::from_team(team, "a").unwrap().spawn();
    say(&mut handle, "go").await;
    assert_eq!(passes(&script).len(), 3);
}

#[tokio::test]
async fn a_reflection_sees_outcomes_and_no_result_of_the_turn() {
    let (mut team, script) = team("outcomes", "reflect_every=2\n");
    team.profile = Some(Profile::Strict);
    let store = team.store.clone().unwrap();
    team.skills()
        .write(&store, "a", "deploy", "d", "SECRET-RESULT", false)
        .unwrap();
    let mut handle = Session::from_team(team, "a").unwrap().spawn();
    say(&mut handle, "earlier message").await;
    script.calls.lock().unwrap().extend([
        ("skill_load", json!({"name": "deploy"})),
        ("skill_load", json!({"name": "nope"})),
        ("skill_write", skill("x")),
    ]);
    say(&mut handle, "go").await;

    let passes = passes(&script);
    let text = passes[0].messages[0].plain_text();
    assert!(text.starts_with("user: go\n"), "{text}");
    assert!(
        text.contains(r#"skill_load {"name":"deploy"} -> ok"#),
        "{text}"
    );
    assert!(
        text.contains(r#"skill_load {"name":"nope"} -> failed"#),
        "{text}"
    );
    assert!(text.contains("-> refused"), "{text}");
    let sent = serde_json::to_string(&passes[0].messages).unwrap();
    assert!(!sent.contains("SECRET-RESULT") && !sent.contains("unknown skill"));
}

#[tokio::test]
async fn a_reflection_offers_only_the_tools_of_the_bot() {
    let (team, script) = team("tools", "");
    let spec = "name='a'\nprovider='s'\nmodel='m'\nlight_model='light'\ntools=['memory']\n\
                reflect_every=1\n";
    std::fs::write(team.global.join("bots/a.toml"), spec).unwrap();
    lessons(&script, [("skill_write", skill("x"))]);
    let mut handle = Session::from_team(team.clone(), "a").unwrap().spawn();
    say(&mut handle, "go").await;

    let passes = passes(&script);
    let mut offered: Vec<&str> = passes[0].tools.iter().map(|t| &*t.name).collect();
    offered.sort_unstable();
    assert_eq!(offered, ["memory_save", "skill_load"]);
    assert!(errors(&passes[1])[0].contains("not available"));
    assert!(team.skills().find("deploy").is_err());
}

/// The calls of a step, each with the fact it saves.
type Calls = Vec<(&'static str, &'static str)>;

/// A provider that runs a program: it gives its own ids to its calls, and waits
/// for their results under them.
#[derive(Clone, Default)]
struct Program {
    /// The calls of each step of a pass; `None` makes the step fail.
    steps: Arc<Mutex<VecDeque<Option<Calls>>>>,
    requests: Arc<Mutex<Vec<Request>>>,
    ended: Arc<Mutex<Vec<String>>>,
}

impl Provider for Program {
    fn stream(&self, request: Request) -> ChunkStream {
        let step = if request.model == "light" {
            self.steps.lock().unwrap().pop_front()
        } else {
            None
        };
        self.requests.lock().unwrap().push(request);
        let mut chunks = Vec::new();
        match step {
            Some(Some(calls)) => chunks.extend(calls.into_iter().map(|(id, text)| {
                Ok(Chunk::ToolCall(ToolCall {
                    id: id.into(),
                    name: "memory_save".into(),
                    arguments: json!({"text": text}),
                }))
            })),
            Some(None) => {
                let lost = veloce_providers::ProviderError::Stream("lost".into());
                return Box::pin(stream::iter([Err(lost)]));
            }
            None => chunks.push(Ok(Chunk::Text("ok".into()))),
        }
        chunks.push(Ok(Chunk::Done {
            usage: Default::default(),
            stop_reason: None,
        }));
        Box::pin(stream::iter(chunks))
    }

    fn end_turn(&self, call_ids: &[String]) {
        self.ended.lock().unwrap().extend_from_slice(call_ids);
    }
}

fn program(test: &str) -> (Team, Program) {
    let (mut team, _) = team(test, "");
    let spec = "name='a'\nprovider='s'\nmodel='m'\nlight_model='light'\ntools=['memory']\n\
                reflect_every=1\n";
    std::fs::write(team.global.join("bots/a.toml"), spec).unwrap();
    let program = Program::default();
    let shared = program.clone();
    team.providers = Arc::new(move |_, _| Ok(Arc::new(shared.clone())));
    (team, program)
}

/// The ids of the calls and of the results of a request, in order.
fn answered(request: &Request) -> (Vec<&str>, Vec<&str>) {
    let parts = || request.messages.iter().flat_map(|m| &m.content);
    let calls = parts().filter_map(|p| match p {
        ContentPart::ToolCall(c) => Some(c.id.as_str()),
        _ => None,
    });
    let results = parts().filter_map(|p| match p {
        ContentPart::ToolResult { call_id, .. } => Some(call_id.as_str()),
        _ => None,
    });
    (calls.collect(), results.collect())
}

#[tokio::test]
async fn a_reflection_answers_the_provider_under_its_own_ids() {
    let (team, program) = program("ids");
    program.steps.lock().unwrap().extend([
        Some(vec![("own-1", "one"), ("own-2", "two")]),
        // Numbered again from the start: told apart.
        Some(vec![("own-1", "three")]),
        Some(vec![("own-3", "four")]),
    ]);
    let mut handle = Session::from_team(team.clone(), "a").unwrap().spawn();
    let events = say(&mut handle, "go").await;

    let requests = program.requests.lock().unwrap().clone();
    let [turn, first, second, third] = requests.as_slice() else {
        panic!("{} requests", requests.len());
    };
    assert!(turn.session.is_some());
    for pass in [first, second, third] {
        assert_eq!(pass.session, None);
        assert_eq!(
            (&pass.system, &pass.tools),
            (&first.system, &first.tools),
            "a kept program would not be resumed"
        );
    }
    let ids = vec!["own-1", "own-2"];
    assert_eq!(answered(second), (ids.clone(), ids));
    let ids = vec!["own-1", "own-2", "own-1-2"];
    assert_eq!(answered(third), (ids.clone(), ids));
    // Three writes in all: the fourth call is not run.
    assert_eq!(learned(&events), 3);
    let saved = team.store.clone().unwrap().list(&team.scopes("a")).unwrap();
    assert_eq!(saved.len(), 3);
    let ended = program.ended.lock().unwrap().clone();
    assert_eq!(ended, ["own-1", "own-2", "own-1", "own-3"]);
}

#[tokio::test]
async fn a_reflection_that_fails_releases_its_calls() {
    let (team, program) = program("lost");
    let steps = [Some(vec![("own-1", "one")]), None];
    program.steps.lock().unwrap().extend(steps);
    let mut handle = Session::from_team(team, "a").unwrap().spawn();
    let events = say(&mut handle, "go").await;
    assert!(warned(&events));
    assert_eq!(*program.ended.lock().unwrap(), ["own-1"]);
}

#[tokio::test]
async fn a_stopped_reflection_releases_its_calls() {
    let (mut team, program) = program("stopped");
    team.profile = Some(Profile::Strict);
    let step = Some(vec![("own-1", "one")]);
    program.steps.lock().unwrap().push_back(step);
    let mut handle = Session::from_team(team, "a").unwrap().spawn();
    let command = Command::SendMessage {
        attachments: Vec::new(),
        text: "go".into(),
        reasoning: None,
    };
    handle.commands.send(command).await.unwrap();
    loop {
        let event = handle.events.recv().await.unwrap();
        if let Event::PermissionAsked { .. } = event {
            handle.commands.send(Command::Cancel).await.unwrap();
        } else if event.ends_turn() {
            break;
        }
    }
    assert!(program.ended.lock().unwrap().contains(&"own-1".to_owned()));
}
