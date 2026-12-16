use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use futures::{StreamExt, stream};
use serde_json::json;
use veloce_core::{Config, ConfigError, Handle, Session, config};
use veloce_policy::{Access, Checkpoints, Decision, Policy, resolve};
use veloce_proto::{BotSpec, Command, Event, Profile, Role, ToolCall};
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
        reasoning: None,
    }
}

async fn say(handle: &mut Handle, text: &str) -> Vec<Event> {
    handle
        .commands
        .send(Command::SendMessage {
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
async fn session_keeps_history_and_drops_failed_turns() {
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
    assert_eq!(history, ["a", "one two", "c"]);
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
    call: ToolCall,
    requests: Arc<Mutex<Vec<Request>>>,
}

impl Provider for Caller {
    fn stream(&self, request: Request) -> ChunkStream {
        let mut requests = self.requests.lock().unwrap();
        let first = requests.len().is_multiple_of(2);
        requests.push(request);
        let chunk = if first {
            Chunk::ToolCall(self.call.clone())
        } else {
            Chunk::Text("done".into())
        };
        let done = Chunk::Done {
            usage: Default::default(),
            stop_reason: None,
        };
        Box::pin(stream::iter([Ok(chunk), Ok(done)]))
    }
}

fn agent(name: &str, tool: &str, args: serde_json::Value) -> (Handle, Caller, PathBuf) {
    let root = temp(name);
    std::fs::create_dir_all(root.join("ws")).unwrap();
    let workspace = root.join("ws").canonicalize().unwrap();
    let private = root.join("home");
    let caller = Caller {
        call: ToolCall {
            id: "c1".into(),
            name: tool.into(),
            arguments: args,
        },
        requests: Arc::default(),
    };
    let context = Context {
        workspace: workspace.clone(),
        private: private.clone(),
        checkpoints: Checkpoints::new(&private, &workspace),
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
