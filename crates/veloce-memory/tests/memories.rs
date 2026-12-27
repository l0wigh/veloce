//! Memories and their search index, which must agree.

use veloce_memory::{MemoryStore, Store};

/// The next memory takes the number of the last one forgotten: an index entry
/// left behind would refuse it, and every one after it.
#[test]
fn a_memory_is_forgotten_whole_or_not_at_all() {
    let dir = std::env::temp_dir().join(format!("veloce-memories-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("veloce.db");
    let store = Store::open(&path).unwrap();
    let scopes = ["global".to_owned()];
    let id = store.put("global", "likes tea", false).unwrap();

    // The index cannot be written: the second half of the deletion fails.
    let raw = rusqlite::Connection::open(&path).unwrap();
    raw.execute_batch("ALTER TABLE memories_fts RENAME TO away")
        .unwrap();
    assert!(store.forget(id, &scopes).is_err());
    raw.execute_batch("ALTER TABLE away RENAME TO memories_fts")
        .unwrap();
    assert_eq!(store.list(&scopes).unwrap().len(), 1);

    assert!(store.forget(id, &scopes).unwrap());
    assert_eq!(store.put("global", "likes coffee", false).unwrap(), id);
    assert_eq!(store.search("coffee", &scopes, 5).unwrap().len(), 1);
    assert!(store.search("tea", &scopes, 5).unwrap().is_empty());
    std::fs::remove_dir_all(&dir).unwrap();
}
