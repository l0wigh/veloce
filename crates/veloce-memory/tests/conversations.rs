//! Columns added to an existing database, and what an export keeps of them.

use std::path::PathBuf;

use veloce_memory::Store;
use veloce_proto::Effort;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("veloce-conv-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn an_older_database_gains_the_reasoning_column() {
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
    let old = store.conversation(1).unwrap().unwrap();
    assert_eq!(
        (old.reasoning, old.updated_at, old.preview),
        (None, None, None)
    );
    assert_eq!((old.provider, old.model), (None, None));
    store.set_reasoning(1, Some(Effort::Max)).unwrap();
    store.set_model(1, Some(("p", "m"))).unwrap();
    drop(store);
    let reopened = Store::open(&path).unwrap();
    assert_eq!(
        reopened.conversations().unwrap()[0].reasoning,
        Some(Effort::Max)
    );
    let chosen = |s: &Store| {
        let c = s.conversation(1).unwrap().unwrap();
        c.provider.zip(c.model)
    };
    assert_eq!(chosen(&reopened), Some(("p".into(), "m".into())));
    reopened.set_model(1, None).unwrap();
    assert_eq!(chosen(&reopened), None);
    assert!(reopened.set_model(2, None).is_err());
}

#[test]
fn export_and_import_keep_the_choices() {
    let dir = scratch("export");
    let source = Store::open(&dir.join("source.db")).unwrap();
    source.create_conversation("a", None).unwrap();
    let id = source.create_conversation("a", None).unwrap().id;
    source.set_reasoning(id, Some(Effort::High)).unwrap();
    source.set_model(id, Some(("p", "m"))).unwrap();
    let dump = source.dump().unwrap();

    let restored = Store::open(&dir.join("restored.db")).unwrap();
    restored.restore(&dump).unwrap();
    let level = |s: &Store, id| s.conversation(id).unwrap().unwrap().reasoning;
    assert_eq!(level(&restored, id), Some(Effort::High));
    assert_eq!(level(&restored, 1), None);
    let model = |s: &Store, id| s.conversation(id).unwrap().unwrap().model;
    assert_eq!(model(&restored, id).as_deref(), Some("m"));
    assert_eq!(model(&restored, 1), None);

    let merged = Store::open(&dir.join("merged.db")).unwrap();
    for _ in 0..3 {
        merged.create_conversation("z", None).unwrap();
    }
    merged.merge(&dump).unwrap();
    let levels: Vec<_> = merged
        .conversations()
        .unwrap()
        .into_iter()
        .filter_map(|c| c.reasoning.map(|r| (c.id, r)))
        .collect();
    assert_eq!(levels, [(5, Effort::High)]);
    assert_eq!(model(&merged, 5).as_deref(), Some("m"));
}

fn trace(call: &str, bot: &str, from: u64, to: u64, text: &str) -> veloce_proto::Trace {
    use veloce_proto::{Event, Trace};
    let inner = Event::Delta {
        id: 1,
        text: text.into(),
    };
    // A call within the call: nesting goes through unchanged.
    let nested = Event::Delegated {
        id: 1,
        call_id: Some("inner".into()),
        bot: "deep".into(),
        event: Box::new(inner),
    };
    Trace {
        call_id: call.into(),
        bot: bot.into(),
        appearance: None,
        started_ms: from,
        ended_ms: to,
        events: vec![Event::Delegated {
            id: 1,
            call_id: Some(call.into()),
            bot: bot.into(),
            event: Box::new(nested),
        }],
    }
}

#[test]
fn an_older_database_gains_the_traces_table_and_keeps_what_it_is_given() {
    let path = scratch("traces").join("veloce.db");
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute_batch(
            "CREATE TABLE conversations(id INTEGER PRIMARY KEY, bot TEXT NOT NULL, folder TEXT,
                 title TEXT NOT NULL DEFAULT '', updated INTEGER NOT NULL DEFAULT 0);
             INSERT INTO conversations(bot, title) VALUES ('a', 'old');",
        )
        .unwrap();
    let store = Store::open(&path).unwrap();
    assert!(store.traces("chat#1").unwrap().is_empty());
    let first = trace("c1", "x", 100, 200, "one");
    store.add_trace("chat#1", &first).unwrap();
    store
        .add_trace("chat#1", &trace("c2", "y", 5, 6, "two"))
        .unwrap();
    store
        .add_trace("chat#2", &trace("c1", "z", 1, 2, "other"))
        .unwrap();
    // The ask went on after its turn: joined, the span widened.
    store
        .add_trace("chat#1", &trace("c1", "x", 300, 400, "three"))
        .unwrap();
    drop(store);
    let store = Store::open(&path).unwrap();
    let all = store.traces("chat#1").unwrap();
    assert_eq!(all.len(), 2);
    assert_eq!((all[0].call_id.as_str(), all[0].bot.as_str()), ("c1", "x"));
    assert_eq!((all[0].started_ms, all[0].ended_ms), (100, 400));
    assert_eq!(all[0].events.len(), 2);
    assert_eq!(all[0].events[0], first.events[0]);
    assert_eq!(all[1].call_id, "c2");
    assert_eq!(store.traces("chat#2").unwrap().len(), 1);
}

#[test]
fn notes_of_an_older_database_are_none_and_kept_ones_come_back_in_order() {
    use veloce_proto::Event;
    let path = scratch("notes").join("veloce.db");
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute_batch(
            "CREATE TABLE conversations(id INTEGER PRIMARY KEY, bot TEXT NOT NULL, folder TEXT,
                 title TEXT NOT NULL DEFAULT '', updated INTEGER NOT NULL DEFAULT 0);",
        )
        .unwrap();
    let store = Store::open(&path).unwrap();
    assert!(store.notes("chat#1").unwrap().is_empty());
    let learned = Event::Learned {
        id: 1,
        summary: "memory_save x".into(),
        tool: "memory_save".into(),
        subject: "x".into(),
        result: "Saved".into(),
    };
    let ended = Event::Passed { id: 1 };
    store
        .add_notes("chat#1", 7, &[learned.clone(), ended.clone()])
        .unwrap();
    store.add_notes("chat#2", 3, &[ended.clone()]).unwrap();
    drop(store);
    let store = Store::open(&path).unwrap();
    assert_eq!(
        store.notes("chat#1").unwrap(),
        [(7, learned), (7, ended.clone())]
    );
    assert_eq!(store.notes("chat#2").unwrap(), [(3, ended)]);
}

#[test]
fn deleting_a_conversation_deletes_its_traces() {
    let path = scratch("traces-delete").join("veloce.db");
    let store = Store::open(&path).unwrap();
    let kept = store.create_conversation("a", None).unwrap();
    let doomed = store.create_conversation("a", None).unwrap();
    for c in [&kept, &doomed] {
        store
            .add_trace(&veloce_memory::chat_key(c.id), &trace("c", "x", 1, 2, "t"))
            .unwrap();
    }
    store.delete_conversation(doomed.id).unwrap();
    assert!(
        store
            .traces(&veloce_memory::chat_key(doomed.id))
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        store
            .traces(&veloce_memory::chat_key(kept.id))
            .unwrap()
            .len(),
        1
    );
}
