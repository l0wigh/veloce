//! The registry of cron jobs: an older database gains the table.

use std::path::PathBuf;

use veloce_memory::{Store, chat_key};
use veloce_proto::{CronJob, Message, Overlap, Role};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("veloce-cronjobs-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn job(id: &str) -> CronJob {
    CronJob {
        id: id.into(),
        bot: "helper".into(),
        name: id.rsplit('/').next().unwrap().into(),
        schedule: "0 * * * *".into(),
        prompt: "report".into(),
        conversation: None,
        dedicated: false,
        enabled: true,
        catch_up: false,
        on_overlap: Overlap::Skip,
        last_run: None,
        next_run: None,
        last_ticket: None,
    }
}

#[test]
fn a_cron_job_is_written_read_and_updated() {
    let path = scratch("crud").join("veloce.db");
    let store = Store::open(&path).unwrap();
    assert_eq!(store.cronjob("helper/daily").unwrap(), None);
    assert!(store.cronjobs().unwrap().is_empty());

    // Two jobs, listed by id, not by insertion order.
    store.upsert_cronjob(&job("helper/zeta")).unwrap();
    store.upsert_cronjob(&job("helper/alpha")).unwrap();
    let listed = store.cronjobs().unwrap();
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0].id, "helper/alpha");
    assert_eq!(listed[1].id, "helper/zeta");
    let read = store.cronjob("helper/alpha").unwrap().unwrap();
    assert_eq!(read.bot, "helper");
    assert_eq!(read.name, "alpha");
    assert_eq!(read.schedule, "0 * * * *");
    assert_eq!(read.prompt, "report");
    assert_eq!(read.conversation, None);
    assert!(read.enabled);
    assert!(!read.catch_up);
    assert_eq!(read.on_overlap, Overlap::Skip);
    assert_eq!(read.last_run, None);
    assert_eq!(read.next_run, None);
    assert_eq!(read.last_ticket, None);

    // A job written with its run state already known keeps it.
    let mut ran = job("helper/beta");
    ran.conversation = Some(9);
    ran.dedicated = true;
    ran.last_run = Some(50);
    ran.next_run = Some(60);
    ran.last_ticket = Some(2);
    store.upsert_cronjob(&ran).unwrap();
    let read = store.cronjob("helper/beta").unwrap().unwrap();
    assert_eq!(read.conversation, Some(9));
    assert!(read.dedicated);
    assert_eq!(read.last_run, Some(50));
    assert_eq!(read.next_run, Some(60));
    assert_eq!(read.last_ticket, Some(2));

    // The run state is set apart, the declaration apart.
    store
        .set_cronjob_conversation("helper/alpha", 7, true)
        .unwrap();
    store.set_cronjob_run("helper/alpha", 100, 200, 3).unwrap();
    store.set_cronjob_enabled("helper/alpha", false).unwrap();
    let read = store.cronjob("helper/alpha").unwrap().unwrap();
    assert_eq!(read.conversation, Some(7));
    assert!(read.dedicated);
    assert_eq!(read.last_run, Some(100));
    assert_eq!(read.next_run, Some(200));
    assert_eq!(read.last_ticket, Some(3));
    assert!(!read.enabled);
    // The next run moves alone, and clears.
    store
        .set_cronjob_next_run("helper/alpha", Some(300))
        .unwrap();
    assert_eq!(
        store.cronjob("helper/alpha").unwrap().unwrap().next_run,
        Some(300)
    );
    store.set_cronjob_next_run("helper/alpha", None).unwrap();
    assert_eq!(
        store.cronjob("helper/alpha").unwrap().unwrap().next_run,
        None
    );
    store
        .set_cronjob_next_run("helper/alpha", Some(200))
        .unwrap();

    // An upsert updates the declaration and preserves the run state.
    let mut changed = job("helper/alpha");
    changed.schedule = "30 * * * *".into();
    changed.prompt = "report again".into();
    changed.enabled = true;
    changed.catch_up = true;
    changed.on_overlap = Overlap::Allow;
    store.upsert_cronjob(&changed).unwrap();
    store.upsert_cronjob(&changed).unwrap();
    let listed = store.cronjobs().unwrap();
    assert_eq!(listed.len(), 3);
    let read = store.cronjob("helper/alpha").unwrap().unwrap();
    assert_eq!(read.schedule, "30 * * * *");
    assert_eq!(read.prompt, "report again");
    assert!(read.enabled);
    assert!(read.catch_up);
    assert_eq!(read.on_overlap, Overlap::Allow);
    // What a run wrote stays.
    assert_eq!(read.conversation, Some(7));
    assert!(read.dedicated);
    assert_eq!(read.last_run, Some(100));
    assert_eq!(read.next_run, Some(200));
    assert_eq!(read.last_ticket, Some(3));
    // And the other jobs are untouched.
    assert_eq!(
        store.cronjob("helper/zeta").unwrap().unwrap().schedule,
        "0 * * * *"
    );

    // The SQL defaults match the Rust ones.
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute(
            "INSERT INTO cronjobs(id, bot, name, schedule, prompt)
             VALUES ('helper/raw', 'helper', 'raw', '* * * * *', 'p')",
            [],
        )
        .unwrap();
    let raw = store.cronjob("helper/raw").unwrap().unwrap();
    assert!(raw.enabled);
    assert!(!raw.catch_up);
    assert_eq!(raw.on_overlap, Overlap::Skip);
    assert_eq!(raw.conversation, None);
    assert!(!raw.dedicated);

    // Deleted, a job is gone; its tickets are not its business here.
    store.delete_cronjob("helper/alpha").unwrap();
    assert_eq!(store.cronjob("helper/alpha").unwrap(), None);
    assert_eq!(store.cronjobs().unwrap().len(), 3);
}

#[test]
fn prune_tasks_keeps_the_most_recent_of_a_kind() {
    let store = Store::open(&scratch("prune-tasks").join("veloce.db")).unwrap();
    // Tickets of two kinds in one conversation, and one elsewhere.
    for id in 1..=5 {
        store.insert_task(id, 1, "a", "b", "cron", "run").unwrap();
    }
    store
        .insert_task(6, 1, "a", "b", "ask", "question")
        .unwrap();
    store.insert_task(7, 2, "a", "b", "cron", "run").unwrap();

    // The three oldest cron tickets of conversation 1 go, the rest stays.
    assert_eq!(store.prune_tasks(1, "cron", 2).unwrap(), 3);
    let left: Vec<i64> = store.tasks(1).unwrap().iter().map(|t| t.id).collect();
    assert_eq!(left, [4, 5, 6]);
    // Nothing left to prune.
    assert_eq!(store.prune_tasks(1, "cron", 2).unwrap(), 0);
    // Another kind, another conversation: untouched.
    assert_eq!(store.prune_tasks(1, "ask", 2).unwrap(), 0);
    assert_eq!(store.tasks(2).unwrap().len(), 1);
    // Keeping none deletes all of the kind.
    assert_eq!(store.prune_tasks(2, "cron", 0).unwrap(), 1);
    assert!(store.tasks(2).unwrap().is_empty());
}

#[test]
fn prune_messages_keeps_the_last_and_their_index() {
    let path = scratch("prune-messages").join("veloce.db");
    let store = Store::open(&path).unwrap();
    let conv = store.create_conversation("a", None).unwrap();
    let key = chat_key(conv.id);
    for text in ["one", "two", "three", "four", "five"] {
        store
            .append(&key, &Message::text(Role::User, text))
            .unwrap();
    }
    // Another conversation is not touched.
    let other = store.create_conversation("a", None).unwrap();
    store
        .append(&chat_key(other.id), &Message::text(Role::User, "elsewhere"))
        .unwrap();

    assert_eq!(store.prune_messages(conv.id, 2).unwrap(), 3);
    let (_, messages) = store.load(&key).unwrap();
    let texts: Vec<String> = messages.iter().map(|(_, m)| m.plain_text()).collect();
    assert_eq!(texts, ["four", "five"]);
    // The indexed text of the deleted messages goes with them.
    assert!(store.search_archive(&key, "one", 10).unwrap().is_empty());
    assert!(store.search_archive(&key, "three", 10).unwrap().is_empty());
    assert_eq!(store.search_archive(&key, "five", 10).unwrap().len(), 1);
    // No indexed text is left without its message.
    let db = rusqlite::Connection::open(&path).unwrap();
    let orphans: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM messages_fts WHERE rowid NOT IN (SELECT id FROM messages)",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(orphans, 0);
    // The other conversation keeps its message.
    assert_eq!(store.load(&chat_key(other.id)).unwrap().1.len(), 1);
    // Nothing left to prune.
    assert_eq!(store.prune_messages(conv.id, 2).unwrap(), 0);
}

#[test]
fn an_older_database_gains_the_cronjobs_table() {
    let path = scratch("migrate").join("veloce.db");
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute_batch(
            "CREATE TABLE conversations(id INTEGER PRIMARY KEY, bot TEXT NOT NULL, folder TEXT,
                 title TEXT NOT NULL DEFAULT '', updated INTEGER NOT NULL DEFAULT 0);
             INSERT INTO conversations(bot, title) VALUES ('a', 'old');
             CREATE TABLE cronjobs(id TEXT PRIMARY KEY, bot TEXT NOT NULL, name TEXT NOT NULL,
                 schedule TEXT NOT NULL, prompt TEXT NOT NULL, conversation INTEGER,
                 enabled INTEGER NOT NULL DEFAULT 1, catch_up INTEGER NOT NULL DEFAULT 0,
                 on_overlap TEXT NOT NULL DEFAULT 'skip', last_run INTEGER, next_run INTEGER,
                 last_ticket INTEGER);
             INSERT INTO cronjobs(id, bot, name, schedule, prompt)
                 VALUES ('helper/old', 'helper', 'old', '* * * * *', 'p');",
        )
        .unwrap();
    let store = Store::open(&path).unwrap();
    // What the old base held is still there.
    assert_eq!(store.conversation(1).unwrap().unwrap().bot, "a");
    // A base from before `dedicated` gains the column, false by default.
    let old = store.cronjob("helper/old").unwrap().unwrap();
    assert!(!old.dedicated);
    // The table is really there.
    let count: i64 = rusqlite::Connection::open(&path)
        .unwrap()
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'cronjobs'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 1);
    // And a job can be written at once.
    store.upsert_cronjob(&job("helper/daily")).unwrap();
    assert_eq!(
        store.cronjob("helper/daily").unwrap().unwrap().bot,
        "helper"
    );
}
