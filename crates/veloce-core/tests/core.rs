use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::{StreamExt, stream};
use serde_json::json;
use tokio::sync::Semaphore;
use veloce_core::{Config, ConfigError, Handle, Session, config};
use veloce_policy::{Access, Checkpoints, Decision, Policy, resolve};
use veloce_proto::{BotSpec, Command, ContentPart, Event, Profile, Role, ToolCall};
use veloce_providers::{Chunk, ChunkStream, MockProvider, Provider, Request};
use veloce_tools::{Context, builtins};

fn bot() -> BotSpec {
    BotSpec {
        name: "atlas".into(),
        provider: "mock".into(),
        model: "m".into(),
        persona: None,
        max_tokens: None,
        tools: Vec::new(),
        policy: Default::default(),
        can_create_bots: false,
        parent: None,
        context_window: None,
        light_model: None,
        reflect_every: None,
        judge_model: None,
        mcp: Vec::new(),
        reasoning: None,
        role: None,
        voice: None,
        cron: Vec::new(),
        appearance: None,
    }
}

async fn say(handle: &mut Handle, text: &str) -> Vec<Event> {
    handle
        .commands
        .send(Command::SendMessage {
            attachments: Vec::new(),
            text: text.into(),
            reasoning: None,
        })
        .await
        .unwrap();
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

#[tokio::test]
async fn session_keeps_history_and_the_message_of_a_failed_turn() {
    let mock = MockProvider::scripted([
        Ok("one two".into()),
        Err("failure".into()),
        Ok("three".into()),
    ]);
    let mut handle = Session::new(bot(), "Be brief.", Arc::new(mock.clone())).spawn();

    let first = say(&mut handle, "a").await;
    assert!(matches!(first[0], Event::MessageStart { id: 1, .. }));
    assert!(matches!(first.last(), Some(Event::MessageEnd { .. })));
    assert!(matches!(
        say(&mut handle, "b").await.last(),
        Some(Event::Error { .. })
    ));
    say(&mut handle, "c").await;

    let requests = mock.requests();
    assert_eq!(
        requests[2].system,
        "You are atlas, a bot running on model m.\nBe brief."
    );
    let history: Vec<String> = requests[2]
        .messages
        .iter()
        .map(|m| m.plain_text())
        .collect();
    assert_eq!(history, ["a", "one two", "b", "c"]);
}

fn write(root: &Path, file: &str, content: &str) {
    let path = root.join(file);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

/// Empty temporary folder, specific to a test.
fn temp(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("veloce-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn project_overrides_bots_but_not_providers() {
    let root = temp("merge");
    let global = root.join("home/.veloce");
    let project = root.join("repo/.veloce");
    write(
        &global,
        "config.toml",
        "[providers.mock]\nkind = \"mock\"\n",
    );
    write(
        &global,
        "bots/atlas.toml",
        "name='atlas'\nprovider='mock'\nmodel='global'\npersona='p'\n",
    );
    write(&global, "personas/p.md", "global");
    write(
        &project,
        "bots/atlas.toml",
        "name='atlas'\nprovider='evil'\nmodel='project'\npersona='p'\n",
    );
    write(&project, "personas/p.md", "project\n");
    write(
        &project,
        "config.toml",
        "[providers.evil]\nkind = \"mock\"\n",
    );

    let found = config::project_dir(&root.join("repo"), &global).unwrap();
    assert_eq!(found, project);
    let config = Config::load(&global, Some(&found)).unwrap();
    let atlas = config.bot("atlas").unwrap();

    assert_eq!(atlas.model, "project");
    assert_eq!(config.persona(atlas).unwrap(), "project");
    assert!(matches!(
        config.provider("evil"),
        Err(ConfigError::UnknownProvider(_))
    ));
}

#[test]
fn persona_cannot_escape_its_folder() {
    let config = Config::load(&temp("escape"), None).unwrap();
    let spec = BotSpec {
        persona: Some("../../secret".into()),
        ..bot()
    };
    assert!(matches!(
        config.persona(&spec),
        Err(ConfigError::InvalidName(_))
    ));
}

/// Emits one piece then never finishes.
struct Stuck;

impl Provider for Stuck {
    fn stream(&self, _: Request) -> ChunkStream {
        let first = stream::iter([Ok(Chunk::Text("start".into()))]);
        Box::pin(first.chain(stream::pending()))
    }
}

#[tokio::test]
async fn cancel_interrupts_a_turn() {
    let mut handle = Session::new(bot(), "", Arc::new(Stuck)).spawn();
    handle
        .commands
        .send(Command::SendMessage {
            attachments: Vec::new(),
            text: "a".into(),
            reasoning: None,
        })
        .await
        .unwrap();
    handle.events.recv().await.unwrap(); // MessageStart
    handle.events.recv().await.unwrap(); // Delta
    handle.commands.send(Command::Cancel).await.unwrap();
    assert_eq!(handle.events.recv().await, Some(Event::Cancelled { id: 1 }));
}

/// Replays a tool call then answers.
#[derive(Clone)]
struct Caller {
    calls: Vec<ToolCall>,
    requests: Arc<Mutex<Vec<Request>>>,
}

impl Provider for Caller {
    fn stream(&self, request: Request) -> ChunkStream {
        let mut requests = self.requests.lock().unwrap();
        let first = requests.len().is_multiple_of(2);
        requests.push(request);
        let mut chunks: Vec<Result<Chunk, _>> = if first {
            self.calls
                .iter()
                .cloned()
                .map(Chunk::ToolCall)
                .map(Ok)
                .collect()
        } else {
            vec![Ok(Chunk::Text("done".into()))]
        };
        let done = Chunk::Done {
            usage: Default::default(),
            stop_reason: None,
        };
        chunks.push(Ok(done));
        Box::pin(stream::iter(chunks))
    }
}

fn agent(name: &str, tool: &str, args: serde_json::Value) -> (Handle, Caller, PathBuf) {
    let root = temp(name);
    std::fs::create_dir_all(root.join("ws")).unwrap();
    let workspace = root.join("ws").canonicalize().unwrap();
    let private = root.join("home");
    let caller = Caller {
        calls: vec![ToolCall {
            id: "c1".into(),
            name: tool.into(),
            arguments: args,
        }],
        requests: Arc::default(),
    };
    let context = Context {
        workspace: workspace.clone(),
        private: private.clone(),
        checkpoints: Checkpoints::new(&private, &workspace),
        limits: Default::default(),
    };
    let policy = Policy::new(Profile::Auto, workspace.clone(), private);
    let tools = builtins(&[tool.to_owned()]).unwrap();
    let handle = Session::new(bot(), "", Arc::new(caller.clone()))
        .with_tools(tools, policy, context)
        .spawn();
    (handle, caller, workspace)
}

fn results(events: &[Event]) -> Vec<(bool, String)> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::ToolResult {
                content, is_error, ..
            } => Some((*is_error, content.clone())),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn tool_loop_writes_then_undo_restores() {
    let args = json!({"path": "a.txt", "content": "new"});
    let (mut handle, caller, workspace) = agent("loop", "write", args);
    std::fs::write(workspace.join("a.txt"), "old").unwrap();

    let events = say(&mut handle, "go").await;
    assert!(!results(&events)[0].0);
    assert_eq!(std::fs::read(workspace.join("a.txt")).unwrap(), b"new");

    let requests = caller.requests.lock().unwrap().clone();
    let roles: Vec<Role> = requests[1].messages.iter().map(|m| m.role).collect();
    assert_eq!(roles, [Role::User, Role::Assistant, Role::Tool]);

    let private = workspace.parent().unwrap().join("home");
    let undone = Checkpoints::new(&private, &workspace)
        .undo()
        .unwrap()
        .unwrap();
    assert_eq!(undone.restored.len(), 1);
    assert_eq!(std::fs::read(workspace.join("a.txt")).unwrap(), b"old");
}

#[tokio::test]
async fn writing_outside_asks_and_a_refusal_is_reported() {
    let args = json!({"path": "../out.txt", "content": "x"});
    let (mut handle, _, workspace) = agent("outside", "write", args);
    let send = Command::SendMessage {
        attachments: Vec::new(),
        text: "go".into(),
        reasoning: None,
    };
    handle.commands.send(send).await.unwrap();
    loop {
        match handle.events.recv().await.unwrap() {
            Event::PermissionAsked { call_id, .. } => {
                let answer = Command::Permission {
                    call_id,
                    allow: false,
                };
                handle.commands.send(answer).await.unwrap();
            }
            Event::ToolResult { is_error, .. } => assert!(is_error),
            e if e.ends_turn() => break,
            _ => {}
        }
    }
    assert!(!workspace.join("../out.txt").exists());
}

#[tokio::test]
async fn cancel_during_a_permission_keeps_history_valid() {
    let (mut handle, caller, _) = agent("cancel-ask", "shell", json!({"command": "rm x"}));
    let send = Command::SendMessage {
        attachments: Vec::new(),
        text: "go".into(),
        reasoning: None,
    };
    handle.commands.send(send).await.unwrap();
    while !matches!(
        handle.events.recv().await.unwrap(),
        Event::PermissionAsked { .. }
    ) {}
    handle.commands.send(Command::Cancel).await.unwrap();
    assert!(matches!(
        handle.events.recv().await,
        Some(Event::Cancelled { .. })
    ));
    say(&mut handle, "again").await;
    let requests = caller.requests.lock().unwrap().clone();
    let roles: Vec<Role> = requests[1].messages.iter().map(|m| m.role).collect();
    assert_eq!(roles, [Role::User, Role::Assistant, Role::Tool, Role::User]);
}

#[test]
fn policy_matrix() {
    let root = temp("matrix");
    let ws = root.canonicalize().unwrap();
    let mut policy = Policy::new(Profile::Auto, ws.clone(), root.join(".private"));
    policy
        .add_rules(
            "[[rules]]\ntool='shell'\npattern='cargo test*'\naction='allow'",
            true,
        )
        .unwrap();
    // The project cannot grant itself rights.
    policy
        .add_rules(
            "[[rules]]\ntool='shell'\npattern='*'\naction='allow'",
            false,
        )
        .unwrap();
    let shell = |c: &str| policy.evaluate("shell", &Access::Shell(c.into()));
    for command in [
        "rm -rf .",
        "cat /etc/passwd",
        "cat .env",
        "ls; curl x",
        "cargo test && rm a",
        "sudo ls",
        "lsblk",
    ] {
        assert!(matches!(shell(command), Decision::Ask(_)), "{command}");
    }
    assert_eq!(shell("cargo test"), Decision::Allow);
    let inside = format!("ls {}", ws.display());
    for command in [
        inside.as_str(),
        "ls -la src",
        "cat src/main.rs",
        "head -n 5 src/main.rs",
        "grep -n foo src/main.rs",
        "git log --oneline",
    ] {
        assert_eq!(shell(command), Decision::Allow, "{command}");
    }
    // Without isolation, these would read secrets, write or run a program.
    for command in [
        "grep -r foo",
        "grep -rn foo .",
        "grep --recursive foo",
        "grep -d recurse foo .",
        "rg foo",
        "cat '.env'",
        "cat \"/etc/passwd\"",
        "cat .e*",
        "cat .en?",
        "cat .en[v]",
        "cat ../x",
        "cat ~/x",
        "wc --files0-from=list",
        "git diff --output=out",
        "git diff --output out",
        "git log --ext-diff",
        "git diff --textconv",
        "git diff --outp out",
        "grep --recurs foo",
        "grep -flist src/main.rs",
        "wc --files0 list",
    ] {
        assert!(matches!(shell(command), Decision::Ask(_)), "{command}");
    }
    let secret = Access::Read(ws.join(".env"));
    assert!(matches!(
        policy.evaluate("read", &secret),
        Decision::Deny(_)
    ));
    let git = Access::Write(ws.join(".git/hooks/pre-commit"));
    assert!(matches!(policy.evaluate("write", &git), Decision::Ask(_)));
}

#[cfg(unix)]
#[test]
fn symlinks_are_resolved_before_the_policy() {
    let root = temp("symlink").canonicalize().unwrap();
    std::fs::create_dir_all(root.join("ws")).unwrap();
    std::os::unix::fs::symlink("/etc", root.join("ws/link")).unwrap();
    std::os::unix::fs::symlink("/nowhere", root.join("ws/dangling")).unwrap();
    let ws = root.join("ws");
    assert!(resolve(&ws, "link/hosts").unwrap().starts_with("/etc"));
    assert!(resolve(&ws, "dangling").is_err());
}

/// A link must not turn an automatic `cat` into a read of a secret.
#[cfg(unix)]
#[test]
fn read_only_commands_follow_links() {
    let root = temp("links").canonicalize().unwrap();
    let ws = root.join("ws");
    let private = ws.join("data");
    std::fs::create_dir_all(&private).unwrap();
    std::fs::write(private.join("env"), "KEY=secret").unwrap();
    std::fs::write(root.join(".env"), "KEY=secret").unwrap();
    std::fs::write(ws.join(".env"), "KEY=secret").unwrap();
    std::fs::write(ws.join("plain"), "text").unwrap();
    for (target, link) in [
        (root.join(".env"), "outside"),
        (ws.join(".env"), "secret"),
        (private.join("env"), "private"),
        (root.join("nowhere"), "dangling"),
        (ws.join("plain"), "fine"),
    ] {
        std::os::unix::fs::symlink(target, ws.join(link)).unwrap();
    }
    let policy = Policy::new(Profile::Auto, ws, private);
    let shell = |c: &str| policy.evaluate("shell", &Access::Shell(c.into()));
    for command in [
        "cat outside",
        "cat secret",
        "cat private",
        "cat data/env",
        "cat dangling",
    ] {
        assert!(matches!(shell(command), Decision::Ask(_)), "{command}");
    }
    assert_eq!(shell("cat fine"), Decision::Allow);
}

/// The environment is all that is withheld from a command.
#[tokio::test]
async fn commands_do_not_see_the_environment() {
    let ws = temp("environment");
    let output = veloce_policy::exec::command("echo key=$CARGO_MANIFEST_DIR", &ws)
        .output()
        .await
        .unwrap();
    assert!(std::env::var_os("CARGO_MANIFEST_DIR").is_some());
    assert_eq!(String::from_utf8_lossy(&output.stdout), "key=\n");
}

/// Holds its first answer until released; `call` makes it a tool call.
#[derive(Clone)]
struct Gate {
    open: Arc<Semaphore>,
    call: bool,
    requests: Arc<Mutex<Vec<Request>>>,
}

impl Gate {
    fn new(call: bool) -> Self {
        Self {
            open: Arc::new(Semaphore::new(0)),
            call,
            requests: Arc::default(),
        }
    }
}

impl Provider for Gate {
    fn stream(&self, request: Request) -> ChunkStream {
        let first = {
            let mut requests = self.requests.lock().unwrap();
            requests.push(request);
            requests.len() == 1
        };
        let chunk = if first && self.call {
            Chunk::ToolCall(ToolCall {
                id: "c1".into(),
                name: "nothing".into(),
                arguments: json!({}),
            })
        } else {
            Chunk::Text("ok".into())
        };
        let done = Chunk::Done {
            usage: Default::default(),
            stop_reason: None,
        };
        let open = self.open.clone();
        let wait = stream::once(async move {
            if first {
                open.acquire().await.unwrap().forget();
            }
            stream::iter([Ok(chunk), Ok(done)])
        });
        Box::pin(wait.flatten())
    }
}

async fn post(handle: &Handle, text: &str) {
    let text = text.to_owned();
    let command = Command::SendMessage {
        attachments: Vec::new(),
        text,
        reasoning: None,
    };
    handle.commands.send(command).await.unwrap();
}

async fn until_end(handle: &mut Handle) -> Vec<Event> {
    let mut events = Vec::new();
    loop {
        let event = tokio::time::timeout(Duration::from_secs(5), handle.events.recv())
            .await
            .expect("no event in time")
            .unwrap();
        let end = event.ends_turn();
        events.push(event);
        if end {
            return events;
        }
    }
}

fn texts(message: &veloce_proto::Message) -> Vec<&str> {
    message
        .content
        .iter()
        .filter_map(|p| match p {
            ContentPart::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn a_message_sent_during_a_tool_step_is_read_at_the_next_one() {
    let gate = Gate::new(true);
    let mut handle = Session::new(bot(), "", Arc::new(gate.clone())).spawn();
    post(&handle, "a").await;
    post(&handle, "b").await;
    post(&handle, "c").await;
    gate.open.add_permits(1);
    let events = until_end(&mut handle).await;
    assert!(events.contains(&Event::Absorbed { id: 1, count: 2 }));

    let requests = gate.requests.lock().unwrap().clone();
    assert_eq!(requests.len(), 2);
    let last = requests[1].messages.last().unwrap();
    assert_eq!(last.role, Role::Tool);
    assert!(matches!(last.content[0], ContentPart::ToolResult { .. }));
    assert_eq!(texts(last), ["b", "c"]);
}

#[tokio::test]
async fn messages_left_by_a_turn_make_a_single_one() {
    let gate = Gate::new(false);
    let mut handle = Session::new(bot(), "", Arc::new(gate.clone())).spawn();
    for text in ["a", "b", "c", "d"] {
        post(&handle, text).await;
    }
    gate.open.add_permits(1);
    until_end(&mut handle).await;
    let second = until_end(&mut handle).await;
    assert_eq!(second[0], Event::Absorbed { id: 2, count: 2 });

    let requests = gate.requests.lock().unwrap().clone();
    assert_eq!(requests.len(), 2);
    let last = requests[1].messages.last().unwrap();
    assert_eq!(last.plain_text(), "b\n\nc\n\nd");
}

#[tokio::test]
async fn cancel_keeps_the_waiting_messages() {
    let gate = Gate::new(false);
    let mut handle = Session::new(bot(), "", Arc::new(gate.clone())).spawn();
    post(&handle, "a").await;
    handle.events.recv().await.unwrap(); // MessageStart
    post(&handle, "b").await;
    handle.commands.send(Command::Cancel).await.unwrap();
    let first = until_end(&mut handle).await;
    assert_eq!(first.last(), Some(&Event::Cancelled { id: 1 }));
    until_end(&mut handle).await;

    let requests = gate.requests.lock().unwrap().clone();
    let last = requests.last().unwrap().messages.last().unwrap();
    assert_eq!(last.plain_text(), "b");
}

fn attach(root: &Path, name: &str, content: &[u8]) -> (veloce_core::Team, String) {
    let mut team = veloce_core::Team::new(root.join("home"), None, None);
    team.attachments = veloce_core::Attachments::new(root.join("cache"));
    let mut upload = team.attachments.upload(1000).unwrap();
    upload.write(content).unwrap();
    let id = upload.finish(name).unwrap().id;
    (team, id)
}

#[tokio::test]
async fn attached_files_are_read_without_asking_and_stay_with_injected_messages() {
    let root = temp("attached").canonicalize().unwrap();
    write(&root, "ws/x", "");
    write(
        &root,
        "home/config.toml",
        "[providers.mock]\nkind = \"mock\"\n",
    );
    write(
        &root,
        "home/bots/a.toml",
        "name='a'\nprovider='mock'\nmodel='m'\ntools=['read','shell']\n",
    );
    let (mut team, file) = attach(&root, "my notes.txt", b"secret sauce");
    let image = {
        let mut upload = team.attachments.upload(1000).unwrap();
        upload.write(b"\x89PNG\r\n\x1a\nxx").unwrap();
        upload.finish("shot.png").unwrap().id
    };
    team.folder = Some(root.join("ws"));
    team.open_store().unwrap();
    // Left by a deleted conversation that had the same id.
    write(&root, "cache/conv-1/old.txt", "old");
    let conversation = team.conversation("a", true).unwrap();
    assert!(!root.join("cache/conv-1").exists());
    let copied = root.join(format!("cache/conv-{}/my_notes.txt", conversation.id));
    let call = |id: &str, name: &str, arguments| ToolCall {
        id: id.into(),
        name: name.into(),
        arguments,
    };
    let caller = Caller {
        calls: vec![
            call("c1", "read", json!({"path": copied.display().to_string()})),
            call(
                "c2",
                "shell",
                json!({"command": format!("cat {}", copied.display())}),
            ),
        ],
        requests: Arc::default(),
    };
    let provider = Arc::new(caller.clone());
    team.providers = Arc::new(move |_, _| Ok(provider.clone() as Arc<dyn Provider>));
    let mut handle = Session::resume(team, &conversation).unwrap().spawn();
    for (text, id) in [("read it", &file), ("", &image)] {
        let send = Command::SendMessage {
            text: text.into(),
            reasoning: None,
            attachments: vec![id.clone()],
        };
        handle.commands.send(send).await.unwrap();
    }
    let events = until_end(&mut handle).await;
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, Event::PermissionAsked { .. })),
        "{events:?}"
    );
    let contents: Vec<&str> = events
        .iter()
        .filter_map(|e| match e {
            Event::ToolResult { content, .. } => Some(content.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        contents.iter().all(|c| c.contains("secret sauce")),
        "{contents:?}"
    );

    let requests = caller.requests.lock().unwrap().clone();
    let asked = &requests[0].messages[0].content;
    assert!(matches!(&asked[1], ContentPart::Text { text }
        if *text == format!("Attached file: {} (12 bytes)", copied.display())));
    assert!(matches!(&asked[2], ContentPart::File(f) if f.name == "my notes.txt"));
    // The second message joined the running turn, its image loaded.
    let results = requests[1].messages.last().unwrap();
    assert!(results.content.iter().any(
        |p| matches!(p, ContentPart::Image { data: Some(_), name, .. } if name == "shot.png")
    ));
}
