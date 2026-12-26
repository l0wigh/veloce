//! Two windows on one conversation, in one process: the hub shares it.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use futures::{StreamExt, stream};
use tokio::sync::{Semaphore, broadcast};
use veloce_core::Team;
use veloce_core::hub::Hub;
use veloce_memory::chat_key;
use veloce_proto::{ConversationState, Event, Role, ToolCall};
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
    team.attachments = veloce_core::Attachments::new(root.join("cache"));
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
                .any(|e| matches!(e, Event::UserMessage { text, .. } if text == "hi"))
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

/// Holds its first answer until released; `call` makes it a tool step.
struct Gate {
    open: Arc<Semaphore>,
    call: bool,
    asked: AtomicBool,
}

impl Provider for Gate {
    fn stream(&self, _request: Request) -> ChunkStream {
        let first = !self.asked.swap(true, Ordering::Relaxed);
        let chunk = if first && self.call {
            Chunk::ToolCall(ToolCall {
                id: "c1".into(),
                name: "nothing".into(),
                arguments: serde_json::json!({}),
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

#[tokio::test]
async fn absorbed_and_merged_messages_leave_the_conversation_idle() {
    // With a tool step the messages join the turn, without they make one more.
    for (call, ends) in [(true, 1), (false, 2)] {
        let mut team = team(if call { "absorbed" } else { "merged" });
        let open = Arc::new(Semaphore::new(0));
        let gate = open.clone();
        team.providers = Arc::new(move |_, _| {
            Ok(Arc::new(Gate {
                open: gate.clone(),
                call,
                asked: AtomicBool::new(false),
            }))
        });
        let id = team.conversation("a", true).unwrap().id;
        let hub = Hub::new(team);
        let mut window = hub.open(id).unwrap();
        let mut states = hub.watch();
        for text in ["a", "b", "c", "d"] {
            hub.send(id, text.into(), None).await.unwrap();
        }
        open.add_permits(1);
        for _ in 0..ends {
            until_turn_ends(&mut window.events).await;
        }
        // Running from the first message to the last turn, then idle.
        assert_eq!(hub.activity()[0].state, ConversationState::Idle, "{call}");
        let told = std::iter::from_fn(|| states.try_recv().ok()).map(|a| a.state);
        assert_eq!(
            told.collect::<Vec<_>>(),
            [ConversationState::Running, ConversationState::Idle]
        );
    }
}

#[tokio::test]
async fn the_other_windows_learn_of_the_attached_files() {
    let team = team("files");
    let mut upload = team.attachments.upload(100).unwrap();
    upload.write(b"notes").unwrap();
    let file = upload.finish("notes.txt").unwrap();
    let id = team.conversation("a", true).unwrap().id;
    let hub = Hub::new(team);
    let mut window = hub.open(id).unwrap();
    let ids = vec![file.id.clone(), "0".repeat(64)];
    hub.send_with(id, "see".into(), None, ids).await.unwrap();
    let seen = until_turn_ends(&mut window.events).await;
    // The one that is gone is left out.
    let event = Event::UserMessage {
        text: "see".into(),
        attachments: vec![file],
        call_id: None,
        replies: Vec::new(),
        spoken: false,
    };
    assert!(seen.contains(&event), "{seen:?}");
}
