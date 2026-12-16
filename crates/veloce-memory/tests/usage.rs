//! Consumption figures in the database.

use veloce_memory::{MemoryStore, Store, UsageRow, chat_key};
use veloce_proto::{Message, Role};

fn path(test: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("veloce-usage-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir.join("veloce.db")
}

fn row(turn: &str, bot: &str, conversation: i64) -> UsageRow {
    UsageRow {
        turn: turn.into(),
        bot: bot.into(),
        provider: "p".into(),
        model: "m".into(),
        purpose: "reply".into(),
        conversation: Some(conversation),
        input: 10,
        output: 2,
        ..UsageRow::default()
    }
}

#[test]
fn a_database_without_the_table_gains_it() {
    let path = path("migration");
    let store = Store::open(&path).unwrap();
    let id = store.create_conversation("a", None).unwrap().id;
    store
        .append(&chat_key(id), &Message::text(Role::User, "kept"))
        .unwrap();
    store.put("global", "fact", false).unwrap();
    drop(store);
    // As left by 0.1.0.
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute_batch("DROP TABLE usage")
        .unwrap();

    let store = Store::open(&path).unwrap();
    assert_eq!(store.load(&chat_key(id)).unwrap().1.len(), 1);
    store.record_usage(&row("t", "a", id)).unwrap();
    let saved = store.usage().unwrap();
    assert_eq!((saved.len(), saved[0].input), (1, 10));
    assert!(saved[0].created > 0 && saved[0].cost_microusd.is_none());
}

#[test]
fn figures_outlive_what_they_counted() {
    let store = Store::open(&path("deletion")).unwrap();
    let first = store.create_conversation("a", None).unwrap().id;
    let second = store.create_conversation("b", None).unwrap().id;
    store.record_usage(&row("1", "a", first)).unwrap();
    store.record_usage(&row("2", "b", second)).unwrap();

    store.delete_conversation(first).unwrap();
    let conversations = |store: &Store| -> Vec<Option<i64>> {
        store
            .usage()
            .unwrap()
            .iter()
            .map(|u| u.conversation)
            .collect()
    };
    assert_eq!(conversations(&store), [None, Some(second)]);
    store.delete_bot_data("b").unwrap();
    assert_eq!(conversations(&store), [None, None]);
    store.wipe().unwrap();
    assert!(store.usage().unwrap().is_empty());
}

#[test]
fn restoring_counts_nothing_twice() {
    let source = Store::open(&path("backup")).unwrap();
    let id = source.create_conversation("a", None).unwrap().id;
    source.record_usage(&row("1", "a", id)).unwrap();
    source.record_usage(&row("1", "a", id)).unwrap();
    let dump = source.dump().unwrap();
    let json = serde_json::to_string(&dump).unwrap();

    // Same installation, after the conversation was deleted.
    source.delete_conversation(id).unwrap();
    source.record_usage(&row("2", "a", id)).unwrap();
    source
        .restore(&serde_json::from_str(&json).unwrap())
        .unwrap();
    let saved = source.usage().unwrap();
    let turns: Vec<&str> = saved.iter().map(|u| u.turn.as_str()).collect();
    assert_eq!(turns, ["2", "1", "1"]);
    assert_eq!(saved[1], dump.usage[0]);

    // An export made before the table existed.
    let mut old: serde_json::Value = serde_json::from_str(&json).unwrap();
    old.as_object_mut().unwrap().remove("usage");
    let old: veloce_memory::Dump = serde_json::from_value(old).unwrap();
    assert!(old.usage.is_empty());
}
