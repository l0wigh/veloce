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
    store.set_reasoning(1, Some(Effort::Max)).unwrap();
    drop(store);
    let reopened = Store::open(&path).unwrap();
    assert_eq!(
        reopened.conversations().unwrap()[0].reasoning,
        Some(Effort::Max)
    );
}

#[test]
fn export_and_import_keep_the_level() {
    let dir = scratch("export");
    let source = Store::open(&dir.join("source.db")).unwrap();
    source.create_conversation("a", None).unwrap();
    let id = source.create_conversation("a", None).unwrap().id;
    source.set_reasoning(id, Some(Effort::High)).unwrap();
    let dump = source.dump().unwrap();

    let restored = Store::open(&dir.join("restored.db")).unwrap();
    restored.restore(&dump).unwrap();
    let level = |s: &Store, id| s.conversation(id).unwrap().unwrap().reasoning;
    assert_eq!(level(&restored, id), Some(Effort::High));
    assert_eq!(level(&restored, 1), None);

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
}
