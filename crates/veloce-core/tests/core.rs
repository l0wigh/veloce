use std::path::Path;
use std::sync::Arc;

use futures::{StreamExt, stream};
use veloce_core::{Config, ConfigError, Handle, Session, config};
use veloce_proto::{BotSpec, Command, Event};
use veloce_providers::{Chunk, ChunkStream, MockProvider, Provider, Request};

fn bot() -> BotSpec {
    BotSpec {
        name: "atlas".into(),
        provider: "mock".into(),
        model: "m".into(),
        persona: None,
        max_tokens: None,
    }
}

async fn say(handle: &mut Handle, text: &str) -> Vec<Event> {
    handle
        .commands
        .send(Command::SendMessage { text: text.into() })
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
        Ok("un deux".into()),
        Err("panne".into()),
        Ok("trois".into()),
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
    assert_eq!(requests[2].system, "You are atlas, a bot.\nBe brief.");
    let history: Vec<String> = requests[2]
        .messages
        .iter()
        .map(|m| m.plain_text())
        .collect();
    assert_eq!(history, ["a", "un deux", "c"]);
}

fn write(root: &Path, file: &str, content: &str) {
    let path = root.join(file);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

/// Dossier temporaire vide, propre à un test.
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

/// Émet un morceau puis ne termine jamais.
struct Stuck;

impl Provider for Stuck {
    fn stream(&self, _: Request) -> ChunkStream {
        let first = stream::iter([Ok(Chunk::Text("début".into()))]);
        Box::pin(first.chain(stream::pending()))
    }
}

#[tokio::test]
async fn cancel_interrupts_a_turn() {
    let mut handle = Session::new(bot(), "", Arc::new(Stuck)).spawn();
    handle
        .commands
        .send(Command::SendMessage { text: "a".into() })
        .await
        .unwrap();
    handle.events.recv().await.unwrap(); // MessageStart
    handle.events.recv().await.unwrap(); // Delta
    handle.commands.send(Command::Cancel).await.unwrap();
    assert_eq!(handle.events.recv().await, Some(Event::Cancelled { id: 1 }));
}
