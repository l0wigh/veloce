//! The durable tickets: interrupted when the server that ran them is gone,
//! listed per conversation, numbered without reuse.

use std::path::PathBuf;
use std::sync::Arc;

use veloce_core::{Store, TaskStore, Team};
use veloce_proto::TaskState;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("veloce-core-tasks-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn opened(name: &str) -> Arc<Store> {
    let mut team = Team::new(scratch(name), None, None);
    team.open_store().unwrap()
}

#[test]
fn a_running_ticket_is_interrupted_when_the_registry_opens() {
    let store = opened("interrupt");
    let tasks = TaskStore::open(store.clone()).unwrap();
    let running = tasks.insert(1, "a", "b", "ask", "a question").unwrap();
    let done = tasks.insert(1, "a", "b", "ask", "another").unwrap();
    tasks
        .set_state(
            done.id,
            TaskState::Done,
            Some("an answer".into()),
            Some(false),
        )
        .unwrap();
    assert_eq!(tasks.list(1).unwrap()[0].state, TaskState::Running);

    // The server that ran them is gone: the registry is opened again.
    drop(tasks);
    let reopened = TaskStore::open(store).unwrap();
    let listed = reopened.list(1).unwrap();
    assert_eq!(listed[0].id, running.id);
    assert_eq!(listed[0].state, TaskState::Interrupted);
    assert!(listed[0].ended.is_some());
    // What was over stays over, with its result.
    assert_eq!(listed[1].state, TaskState::Done);
    assert_eq!(listed[1].result.as_deref(), Some("an answer"));
}

#[test]
fn tickets_are_listed_per_conversation_and_numbers_are_never_reused() {
    let store = opened("list");
    let tasks = TaskStore::open(store.clone()).unwrap();
    let first = tasks.insert(1, "a", "b", "ask", "one").unwrap();
    let second = tasks.insert(2, "a", "c", "subagent", "two").unwrap();
    let third = tasks.insert(1, "a", "b", "ask", "three").unwrap();
    // One global numbering: one more than the largest known.
    assert_eq!((first.id, second.id, third.id), (1, 2, 3));

    // Each conversation sees its own, the oldest first.
    let mine = tasks.list(1).unwrap();
    assert_eq!(
        mine.iter().map(|t| t.id).collect::<Vec<_>>(),
        [first.id, third.id]
    );
    assert_eq!(mine[0].target, "b");
    assert_eq!(tasks.list(2).unwrap().len(), 1);
    assert!(tasks.list(3).unwrap().is_empty());

    // A server that starts again keeps the numbering: never reused.
    drop(tasks);
    let reopened = TaskStore::open(store).unwrap();
    assert_eq!(reopened.insert(1, "a", "b", "ask", "four").unwrap().id, 4);
}
