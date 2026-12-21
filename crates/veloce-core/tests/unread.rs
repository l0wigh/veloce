//! Read and unread: a turn that ends turns the conversation unread, for every
//! window, until one of them reads it.

mod script;

use std::sync::Arc;
use std::time::Duration;

use script::*;
use tokio::sync::{Semaphore, broadcast};
use veloce_core::hub::Hub;

/// The numbers told, once everything that can happen has.
async fn told(changes: &mut broadcast::Receiver<i64>) -> Vec<i64> {
    tokio::time::sleep(Duration::from_secs(1)).await;
    std::iter::from_fn(|| changes.try_recv().ok()).collect()
}

#[tokio::test(start_paused = true)]
async fn a_turn_makes_the_conversation_unread_and_reading_makes_it_read() {
    let f = fixture("unread", "yolo");
    let hub = Hub::new(f.team.clone());
    let id = hub.create("lead", None).unwrap().id;
    let mut changes = hub.watch_conversations();
    assert!(!hub.conversation(id).unwrap().unread);

    f.script.text("lead", "one");
    hub.send(id, "go".into(), None).await.unwrap();
    assert_eq!(told(&mut changes).await, [id]);
    assert!(hub.conversation(id).unwrap().unread);
    assert!(hub.conversations().unwrap()[0].unread);

    // Read: told to everyone, once.
    assert!(!hub.read(id).unwrap().unread);
    assert_eq!(told(&mut changes).await, [id]);
    assert!(!hub.conversation(id).unwrap().unread);
    hub.read(id).unwrap();
    assert!(told(&mut changes).await.is_empty(), "nothing changed");

    // A new turn: unread again.
    f.script.text("lead", "two");
    hub.send(id, "more".into(), None).await.unwrap();
    assert_eq!(told(&mut changes).await, [id]);
    assert!(hub.conversation(id).unwrap().unread);
    assert!(hub.read(9999).is_err());
}

#[tokio::test(start_paused = true)]
async fn a_turn_in_error_is_unread_but_a_stopped_one_is_not() {
    let f = fixture("unread-stop", "yolo");
    let hub = Hub::new(f.team.clone());
    let id = hub.create("lead", None).unwrap().id;
    let mut changes = hub.watch_conversations();

    f.script.on("lead", Gate::Open, Reply::Fail);
    hub.send(id, "go".into(), None).await.unwrap();
    assert_eq!(told(&mut changes).await, [id]);
    hub.read(id).unwrap();
    told(&mut changes).await;

    let gate = Arc::new(Semaphore::new(0));
    f.script.on("lead", Gate::Held(gate), Reply::Text("never"));
    hub.send(id, "wait".into(), None).await.unwrap();
    hub.cancel(id).await.unwrap();
    assert!(told(&mut changes).await.is_empty());
    assert!(!hub.conversation(id).unwrap().unread);
}
