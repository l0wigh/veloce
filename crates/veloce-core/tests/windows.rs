//! Two windows on one conversation, in one process: the hub shares it.

use std::sync::Arc;
use std::time::Duration;

use futures::stream;
use tokio::sync::broadcast;
use veloce_core::Team;
use veloce_core::hub::Hub;
use veloce_memory::chat_key;
use veloce_proto::{Event, Role};
use veloce_providers::{Chunk, ChunkStream, Provider, Request};

/// Answers every request with the same text.
struct Answer;

impl Provider for Answer {
    fn stream(&self, _request: Request) -> ChunkStream {
        Box::pin(stream::iter([
            Ok(Chunk::Text("hello".into())),
            Ok(Chunk::Done {
                usage: Default::default(),
                stop_reason: None,
            }),
        ]))
    }
}

fn team(test: &str) -> Team {
    let root = std::env::temp_dir().join(format!("veloce-windows-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let home = root.join("home");
    std::fs::create_dir_all(home.join("bots")).unwrap();
    std::fs::create_dir_all(root.join("ws")).unwrap();
    std::fs::write(home.join("config.toml"), "[providers.s]\nkind='mock'\n").unwrap();
    std::fs::write(
        home.join("bots/a.toml"),
        "name='a'\nprovider='s'\nmodel='m'\n",
    )
    .unwrap();
    let folder = root.join("ws").canonicalize().unwrap();
    let mut team = Team::new(home, None, Some(folder));
    team.providers = Arc::new(|_, _| Ok(Arc::new(Answer)));
    team.open_store().unwrap();
    team
}

/// Reads a window until its turn ends.
async fn until_turn_ends(events: &mut broadcast::Receiver<Event>) -> Vec<Event> {
    let mut seen = Vec::new();
    loop {
        let event = tokio::time::timeout(Duration::from_secs(5), events.recv())
            .await
            .expect("no event in time")
            .expect("window closed");
        let ends = event.ends_turn();
        seen.push(event);
        if ends {
            return seen;
        }
    }
}

#[tokio::test]
async fn two_windows_share_one_conversation_without_refusal() {
    let team = team("shared");
    let store = team.store.clone().unwrap();
    let id = team.conversation("a", true).unwrap().id;
    let hub = Hub::new(team);

    // Phone and desktop open the same conversation: neither is refused.
    let mut phone = hub.open(id).unwrap();
    let mut desktop = hub.open(id).unwrap();
    hub.send(id, "hi".into(), None).await.unwrap();

    for window in [&mut phone.events, &mut desktop.events] {
        let seen = until_turn_ends(window).await;
        assert!(
            seen.iter()
                .any(|e| matches!(e, Event::UserMessage { text } if text == "hi"))
        );
        assert!(
            seen.iter()
                .any(|e| matches!(e, Event::Delta { text, .. } if text == "hello"))
        );
    }

    // One copy of each message in the database.
    let (_, saved) = store.load(&chat_key(id)).unwrap();
    let roles: Vec<Role> = saved.iter().map(|(_, m)| m.role).collect();
    assert_eq!(roles, [Role::User, Role::Assistant]);
}
