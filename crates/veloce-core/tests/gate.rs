//! The door a restart puts on the hub: closed only when nothing works, and no
//! turn goes through it then.

mod script;

use std::sync::Arc;
use std::time::Duration;

use script::{Fixture, Gate, Reply, fixture};
use tokio::sync::Semaphore;
use veloce_core::hub::Hub;
use veloce_proto::{ConversationState, Event};

fn start(f: &Fixture) -> (Arc<Hub>, i64) {
    let hub = Arc::new(Hub::new(f.team.clone()));
    let folder = Some(f.folder.to_str().unwrap());
    let id = hub.create("lead", folder).unwrap().id;
    (hub, id)
}

fn states(hub: &Hub) -> Vec<ConversationState> {
    hub.activity().iter().map(|a| a.state).collect()
}

async fn settle() {
    tokio::time::sleep(Duration::from_secs(1)).await;
}

#[tokio::test(start_paused = true)]
async fn closes_only_at_rest_and_refuses_without_a_trace() {
    let f = fixture("gate", "yolo");
    let held = Arc::new(Semaphore::new(0));
    f.script
        .on("lead", Gate::Held(held.clone()), Reply::Text("done"));
    let (hub, id) = start(&f);
    hub.send(id, "work".into(), None).await.unwrap();
    // A message waiting for its turn counts too.
    hub.send(id, "then this".into(), None).await.unwrap();
    settle().await;
    let busy = hub.close().err().unwrap();
    assert_eq!((busy.len(), busy[0].conversation), (1, id));
    assert_eq!(states(&hub), [ConversationState::Running]);

    held.add_permits(1);
    settle().await;
    let closed = hub.close().ok().unwrap();
    // Stored by the time the conversation is said idle.
    let mut window = hub.open(id).unwrap();
    let stored = window.history.len();
    assert!(stored >= 3, "{:#?}", window.history);

    assert!(hub.send(id, "too late".into(), None).await.is_err());
    assert!(hub.undo(id).is_err());
    settle().await;
    assert_eq!(states(&hub), [ConversationState::Idle]);
    assert!(window.events.try_recv().is_err(), "shown to a window");
    let after = hub.open(id).unwrap();
    assert!(after.replay.is_empty(), "{:#?}", after.replay);
    assert_eq!(after.history.len(), stored);

    drop(closed);
    hub.send(id, "again".into(), None).await.unwrap();
    settle().await;
    assert!(hub.open(id).unwrap().history.len() > stored);
}

#[tokio::test(start_paused = true)]
async fn a_pending_permission_keeps_it_open() {
    let f = fixture("gate-permission", "strict");
    f.script
        .calls("lead", vec![script::write("a.txt", "content")]);
    let (hub, id) = start(&f);
    let mut window = hub.open(id).unwrap();
    hub.send(id, "write".into(), None).await.unwrap();
    loop {
        if let Event::PermissionAsked { .. } = window.events.recv().await.unwrap() {
            break;
        }
    }
    assert!(hub.close().is_err());
    assert_eq!(states(&hub), [ConversationState::Permission]);
}

/// Sent and closed at once, over and over: never both, never neither.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_and_the_door_never_both_win() {
    let f = fixture("gate-race", "yolo");
    let never = Arc::new(Semaphore::new(0));
    for _ in 0..100 {
        f.script
            .on("lead", Gate::Held(never.clone()), Reply::Text("never"));
    }
    let (mut sent_first, mut closed_first) = (0, 0);
    for round in 0..100 {
        let (hub, id) = start(&f);
        hub.open(id).unwrap();
        let sending = hub.clone();
        let send = tokio::spawn(async move { sending.send(id, "go".into(), None).await });
        let closing = hub.clone();
        let close = tokio::spawn(async move {
            for _ in 0..round {
                tokio::task::yield_now().await;
            }
            closing.close()
        });
        let (sent, closed) = (send.await.unwrap(), close.await.unwrap());
        assert_ne!(sent.is_ok(), closed.is_ok(), "round {round}");
        if sent.is_ok() {
            sent_first += 1;
        } else {
            closed_first += 1;
        }
    }
    eprintln!("sent first: {sent_first}, closed first: {closed_first}");
}
