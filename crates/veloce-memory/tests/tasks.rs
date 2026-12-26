//! The registry of durable tickets: an older database gains the table.

use std::path::PathBuf;

use veloce_memory::Store;
use veloce_proto::{ContentPart, TaskState};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("veloce-tasks-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn an_older_database_gains_the_tasks_table() {
    let path = scratch("migrate").join("veloce.db");
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute_batch(
            "CREATE TABLE conversations(id INTEGER PRIMARY KEY, bot TEXT NOT NULL, folder TEXT,
                 title TEXT NOT NULL DEFAULT '', updated INTEGER NOT NULL DEFAULT 0);
             INSERT INTO conversations(bot, title) VALUES ('a', 'old');",
        )
        .unwrap();
    let store = Store::open(&path).unwrap();
    // What the old base held is still there.
    assert_eq!(store.conversation(1).unwrap().unwrap().bot, "a");
    // The table is really there.
    let count: i64 = rusqlite::Connection::open(&path)
        .unwrap()
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'tasks'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 1);

    // A ticket is written, listed, and ended.
    let task = store
        .insert_task(1, 1, "a", "b", "ask", "a question")
        .unwrap();
    assert_eq!((task.id, task.state), (1, TaskState::Running));
    assert_eq!(task.ended, None);
    store
        .set_task_state(task.id, TaskState::Done, Some("an answer"), Some(false))
        .unwrap();
    let listed = store.tasks(1).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].state, TaskState::Done);
    assert_eq!(listed[0].result.as_deref(), Some("an answer"));
    assert_eq!(listed[0].is_error, Some(false));
    assert!(listed[0].ended.is_some());
    // Another conversation sees nothing.
    assert!(store.tasks(2).unwrap().is_empty());

    // The input is kept short.
    let long = "x".repeat(10_000);
    let cut = store.insert_task(2, 1, "a", "b", "ask", &long).unwrap();
    assert_eq!(store.max_task_id().unwrap(), 2);
    let kept: String = rusqlite::Connection::open(&path)
        .unwrap()
        .query_row("SELECT input FROM tasks WHERE id = ?1", [cut.id], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(kept.len(), 2000);

    // A server that starts again interrupts what was running, and only that.
    let interrupted = store.interrupt_running_tasks().unwrap();
    assert_eq!(interrupted, vec![cut.id]);
    let listed = store.tasks(1).unwrap();
    assert_eq!(listed[0].state, TaskState::Done);
    assert_eq!(listed[1].state, TaskState::Interrupted);
    assert!(listed[1].ended.is_some());
}

#[test]
fn one_ticket_and_its_kept_input_are_read_back() {
    let path = scratch("one").join("veloce.db");
    let store = Store::open(&path).unwrap();
    // Unknown numbers read as none.
    assert_eq!(store.task(99).unwrap(), None);
    assert_eq!(store.task_input(99).unwrap(), None);

    // One ticket, whatever its conversation, with the input kept to replay it.
    let task = store
        .insert_task(1, 1, "a", "b", "ask", "a question")
        .unwrap();
    let read = store.task(task.id).unwrap().unwrap();
    assert_eq!(read.id, task.id);
    assert_eq!(read.conversation, 1);
    assert_eq!(read.caller, "a");
    assert_eq!(read.target, "b");
    assert_eq!(read.kind, "ask");
    assert_eq!(read.state, TaskState::Running);
    assert_eq!(
        store.task_input(task.id).unwrap().as_deref(),
        Some("a question")
    );

    // The kept input is the truncated one.
    let long = "x".repeat(10_000);
    let cut = store
        .insert_task(2, 2, "a", "c", "subagent", &long)
        .unwrap();
    assert_eq!(store.task_input(cut.id).unwrap().unwrap().len(), 2000);
    assert_eq!(store.task(cut.id).unwrap().unwrap().conversation, 2);
}

#[test]
fn an_answer_is_kept_until_it_is_read() {
    let path = scratch("answer").join("veloce.db");
    // The table as it was before answers were kept in it.
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute_batch(
            "CREATE TABLE tasks(id INTEGER PRIMARY KEY, conversation INTEGER NOT NULL,
                 caller TEXT NOT NULL, target TEXT NOT NULL, kind TEXT, input TEXT, state TEXT,
                 result TEXT NULL, is_error INTEGER NULL, created INTEGER, ended INTEGER NULL);
             INSERT INTO tasks(id, conversation, caller, target, state, result)
                 VALUES (1, 7, 'a', 'b', 'done', 'old');",
        )
        .unwrap();
    let store = Store::open(&path).unwrap();
    assert_eq!(
        store.task(1).unwrap().unwrap().result.as_deref(),
        Some("old")
    );
    // What was over before is not given again.
    assert!(store.kept_answers().unwrap().is_empty());

    let answer = |ticket| ContentPart::Answer {
        call_id: "c".into(),
        ticket,
        bot: "b".into(),
        content: "found".into(),
        is_error: false,
        command: None,
    };
    store.insert_task(2, 7, "a", "b", "ask", "q").unwrap();
    store.keep_answer(2, &answer(2)).unwrap();
    // The number of a command, which has no row.
    store.keep_answer(3, &answer(3)).unwrap();
    drop(store);
    let store = Store::open(&path).unwrap();
    assert_eq!(store.kept_answers().unwrap(), [(2, 7, answer(2))]);
    store.answer_read(2).unwrap();
    assert!(store.kept_answers().unwrap().is_empty());

    // One that does not read is left out, and stops nothing.
    let raw = rusqlite::Connection::open(&path).unwrap();
    raw.execute("UPDATE tasks SET answer = '{' WHERE id = 1", [])
        .unwrap();
    assert!(store.kept_answers().unwrap().is_empty());
}
