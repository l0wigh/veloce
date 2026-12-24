//! The registry of cron jobs: an older database gains the table.

use std::path::{Path, PathBuf};

use veloce_memory::{Store, chat_key};
use veloce_proto::{CronJob, Message, Overlap, Role, TaskState, Trace};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("veloce-cronjobs-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A job as its bot declares it; the id is `<bot>/<name>`.
fn job(id: &str) -> CronJob {
    CronJob {
        id: id.into(),
        bot: id.split('/').next().unwrap().into(),
        name: id.rsplit('/').next().unwrap().into(),
        schedule: "0 * * * *".into(),
        prompt: "report".into(),
        conversation: None,
        dedicated: false,
        title: None,
        enabled: true,
        catch_up: false,
        on_overlap: Overlap::Skip,
        last_run: None,
        next_run: None,
        last_ticket: None,
        missed_run: None,
        missed_why: None,
    }
}

/// A job that ran once in `conversation`, dedicated to it: `ticket` is that run.
fn ran(store: &Store, id: &str, conversation: i64, ticket: i64) {
    store.upsert_cronjob(&job(id)).unwrap();
    store
        .set_cronjob_conversation(id, conversation, true)
        .unwrap();
    store
        .insert_task(ticket, conversation, "helper", "helper", "cron", "report")
        .unwrap();
    store.set_cronjob_run(id, 100, 200, ticket).unwrap();
}

/// What a consulted bot did for a call, without its events.
fn trace(call: &str) -> Trace {
    Trace {
        call_id: call.into(),
        bot: "helper".into(),
        appearance: None,
        started_ms: 0,
        ended_ms: 0,
        events: Vec::new(),
    }
}

/// The columns of `cronjobs`, as the schema declares them.
const COLUMNS: [&str; 16] = [
    "id",
    "bot",
    "name",
    "schedule",
    "prompt",
    "conversation",
    "enabled",
    "catch_up",
    "on_overlap",
    "last_run",
    "next_run",
    "last_ticket",
    "dedicated",
    "title",
    "missed_run",
    "missed_why",
];

/// The columns of `cronjobs` in the file, none without the table.
fn columns(path: &Path) -> Vec<String> {
    let db = rusqlite::Connection::open(path).unwrap();
    let mut query = db
        .prepare("SELECT name FROM pragma_table_info('cronjobs') ORDER BY cid")
        .unwrap();
    let rows = query.query_map([], |r| r.get(0)).unwrap();
    rows.collect::<rusqlite::Result<_>>().unwrap()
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
    changed.title = Some("Report ({date})".into());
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
    assert_eq!(read.title.as_deref(), Some("Report ({date})"));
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
fn prune_tasks_keeps_the_most_recent_of_a_kind_and_what_still_runs() {
    let store = Store::open(&scratch("prune-tasks").join("veloce.db")).unwrap();
    // Tickets of two kinds in one conversation, and two elsewhere.
    for id in 1..=5 {
        store.insert_task(id, 1, "a", "b", "cron", "run").unwrap();
    }
    store
        .insert_task(6, 1, "a", "b", "ask", "question")
        .unwrap();
    store.insert_task(7, 2, "a", "b", "cron", "run").unwrap();
    store.insert_task(8, 2, "a", "b", "cron", "run").unwrap();
    // The runs are over, but an old one of conversation 1 and the last of
    // conversation 2: these still go.
    for id in [1, 3, 4, 5, 6, 7] {
        store
            .set_task_state(id, TaskState::Done, Some("ok"), Some(false))
            .unwrap();
    }

    // Past the two most recent, the cron tickets of conversation 1 that are
    // over go; the one that still runs stays, old as it is.
    assert_eq!(store.prune_tasks(1, "cron", 2).unwrap(), 2);
    let left: Vec<i64> = store.tasks(1).unwrap().iter().map(|t| t.id).collect();
    assert_eq!(left, [2, 4, 5, 6]);
    assert_eq!(store.task(2).unwrap().unwrap().state, TaskState::Running);
    // Nothing left to prune.
    assert_eq!(store.prune_tasks(1, "cron", 2).unwrap(), 0);
    // Once it is over, it goes like the others.
    store
        .set_task_state(2, TaskState::Stopped, None, None)
        .unwrap();
    assert_eq!(store.prune_tasks(1, "cron", 2).unwrap(), 1);
    let left: Vec<i64> = store.tasks(1).unwrap().iter().map(|t| t.id).collect();
    assert_eq!(left, [4, 5, 6]);
    // Another kind, another conversation: untouched.
    assert_eq!(store.prune_tasks(1, "ask", 2).unwrap(), 0);
    assert_eq!(store.tasks(2).unwrap().len(), 2);
    // Keeping none deletes all of the kind, but what still runs.
    assert_eq!(store.prune_tasks(2, "cron", 0).unwrap(), 1);
    let left: Vec<i64> = store.tasks(2).unwrap().iter().map(|t| t.id).collect();
    assert_eq!(left, [8]);
}

#[test]
fn prune_messages_keeps_the_last_and_their_index() {
    let path = scratch("prune-messages").join("veloce.db");
    let store = Store::open(&path).unwrap();
    let conv = store.create_conversation("a", None).unwrap();
    let key = chat_key(conv.id);
    let ids: Vec<i64> = ["one", "two", "three", "four", "five"]
        .into_iter()
        .map(|text| {
            store
                .append(&key, &Message::text(Role::User, text))
                .unwrap()
        })
        .collect();
    // Another conversation is not touched.
    let other = store.create_conversation("a", None).unwrap();
    store
        .append(&chat_key(other.id), &Message::text(Role::User, "elsewhere"))
        .unwrap();

    // Without a summary, every message is still read by the model: none goes.
    assert_eq!(store.prune_messages(conv.id, 2).unwrap(), 0);
    // A summary covers up to "four": what it covers, past the two last, goes.
    store.summarize(&key, "summary", ids[3]).unwrap();
    assert_eq!(store.prune_messages(conv.id, 2).unwrap(), 3);
    let (_, messages) = store.load(&key).unwrap();
    let texts: Vec<String> = messages.iter().map(|(_, m)| m.plain_text()).collect();
    assert_eq!(texts, ["five"]);
    assert!(store.recall(&key, ids[3]).unwrap().is_some());
    assert!(store.recall(&key, ids[0]).unwrap().is_none());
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
fn prune_messages_reaches_the_bots_called_upon_and_the_old_traces() {
    let path = scratch("prune-keys").join("veloce.db");
    let store = Store::open(&path).unwrap();
    let db = rusqlite::Connection::open(&path).unwrap();
    // Conversation 4, a bot it called upon and one that bot called; then
    // conversation 42 and its own: its number only begins the same way.
    let main = chat_key(4);
    let helper = format!("{main}/helper");
    let deep = format!("{helper}/deep");
    let twin = chat_key(42);
    let twin_helper = format!("{twin}/helper");
    let keys = [&main, &helper, &deep, &twin, &twin_helper];
    // Four rounds, the keys in turn: the messages of the keys are interleaved.
    let mut ids: [Vec<i64>; 5] = Default::default();
    for round in 1..=4 {
        for (k, key) in keys.iter().enumerate() {
            let said = Message::text(Role::User, format!("w{k}r{round}"));
            ids[k].push(store.append(key, &said).unwrap());
        }
    }
    let [m, h, d, t, th] = ids;
    // A message every ten seconds, in the order they were written.
    db.execute("UPDATE messages SET created = id * 10", [])
        .unwrap();
    let traced = |key: &str, call: &str, created: i64| {
        store.add_trace(key, &trace(call)).unwrap();
        db.execute(
            "UPDATE traces SET created = ?1 WHERE call_id = ?2",
            rusqlite::params![created, call],
        )
        .unwrap();
    };
    // Conversation 4 has a trace from before its messages, one written just
    // before its third message and one after the last.
    traced(&main, "old", m[0] * 10 - 5);
    traced(&main, "early", m[2] * 10 - 5);
    traced(&main, "late", m[3] * 10 + 5);
    traced(&twin, "twin", 1);
    let calls = |key: &str| -> Vec<String> {
        let traces = store.traces(key).unwrap();
        traces.into_iter().map(|t| t.call_id).collect()
    };
    let left = |key: &str| -> Vec<i64> {
        let mut query = db
            .prepare("SELECT id FROM messages WHERE conv = ?1 ORDER BY id")
            .unwrap();
        let rows = query.query_map([key], |r| r.get(0)).unwrap();
        rows.collect::<rusqlite::Result<_>>().unwrap()
    };

    // Without a summary nothing goes: not a message, not a trace.
    assert_eq!(store.prune_messages(4, 2).unwrap(), 0);
    assert_eq!(calls(&main), ["old", "early", "late"]);

    // Each key has its own summary: conversation 4 up to its third message,
    // its helper up to its first only, the deep one up to its third; those
    // of conversation 42 cover everything.
    store.summarize(&main, "summary", m[2]).unwrap();
    store.summarize(&helper, "summary", h[0]).unwrap();
    store.summarize(&deep, "summary", d[2]).unwrap();
    store.summarize(&twin, "summary", t[3]).unwrap();
    store.summarize(&twin_helper, "summary", th[3]).unwrap();
    // What goes is covered by the summary of its key and older than the two
    // last of its key: two messages of the conversation, one of the helper,
    // two of the deep one.
    assert_eq!(store.prune_messages(4, 2).unwrap(), 5);
    assert_eq!(left(&main), &m[2..]);
    // The second of the helper stays: its own summary stops before it,
    // whatever the summary of the conversation covers.
    assert!(h[1] < m[2]);
    assert_eq!(left(&helper), &h[1..]);
    assert_eq!(left(&deep), &d[2..]);
    // The indexed text goes with the messages, key by key.
    assert!(store.recall(&helper, h[0]).unwrap().is_none());
    assert!(store.recall(&helper, h[1]).unwrap().is_some());
    let gone = store.search_archive(&deep, "w2r1", 10).unwrap();
    assert!(gone.is_empty());
    let kept = store.search_archive(&deep, "w2r3", 10).unwrap();
    assert_eq!(kept.len(), 1);
    let orphans: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM messages_fts WHERE rowid NOT IN (SELECT id FROM messages)",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(orphans, 0);
    // The trace older than the newest message that went goes with it. The
    // one written before the oldest message left stays: the messages of a
    // turn are stored when it ends, after its first traces.
    assert_eq!(calls(&main), ["early", "late"]);
    // Conversation 42 and its helper keep everything, covered as it is.
    assert_eq!(left(&twin), t);
    assert_eq!(left(&twin_helper), th);
    assert_eq!(calls(&twin), ["twin"]);
    // Nothing left to prune.
    assert_eq!(store.prune_messages(4, 2).unwrap(), 0);
    assert_eq!(calls(&main), ["early", "late"]);

    // Conversation 42 had as much to lose: it was spared, not out of reach.
    assert_eq!(store.prune_messages(42, 2).unwrap(), 4);
    assert_eq!(left(&twin), &t[2..]);
    assert_eq!(left(&twin_helper), &th[2..]);
    assert!(calls(&twin).is_empty());
    assert_eq!(left(&main), &m[2..]);
    assert_eq!(left(&helper), &h[1..]);
}

#[test]
fn a_deleted_conversation_takes_its_tickets_and_frees_its_cron_job() {
    let store = Store::open(&scratch("delete").join("veloce.db")).unwrap();
    let kept = store.create_conversation("helper", None).unwrap().id;
    let doomed = store.create_conversation("helper", None).unwrap().id;
    // A job in each conversation, and a ticket of another kind.
    ran(&store, "helper/kept", kept, 1);
    ran(&store, "helper/doomed", doomed, 2);
    store
        .insert_task(3, doomed, "helper", "other", "ask", "question")
        .unwrap();

    store.delete_conversation(doomed).unwrap();
    // The job stays, without a conversation: its next run creates one.
    let freed = store.cronjob("helper/doomed").unwrap().unwrap();
    assert_eq!(freed.conversation, None);
    assert!(!freed.dedicated);
    assert_eq!((freed.last_run, freed.next_run), (Some(100), Some(200)));
    // The tickets are gone, and the job no longer cites the one it had.
    assert!(store.tasks(doomed).unwrap().is_empty());
    assert!(store.task(2).unwrap().is_none());
    assert!(store.task(3).unwrap().is_none());
    assert_eq!(freed.last_ticket, None);
    // The job of the other conversation is untouched, and so is its ticket.
    let other = store.cronjob("helper/kept").unwrap().unwrap();
    assert_eq!(other.conversation, Some(kept));
    assert!(other.dedicated);
    assert_eq!(other.last_ticket, Some(1));
    assert_eq!(store.tasks(kept).unwrap().len(), 1);

    // The number is given again: the new conversation inherits nothing.
    let next = store.create_conversation("someone", None).unwrap().id;
    assert_eq!(next, doomed);
    assert!(store.tasks(next).unwrap().is_empty());
    let jobs = store.cronjobs().unwrap();
    assert!(jobs.iter().all(|j| j.conversation != Some(next)));
}

#[test]
fn the_data_of_a_deleted_bot_takes_its_tickets_and_frees_its_cron_jobs() {
    let store = Store::open(&scratch("delete-bot").join("veloce.db")).unwrap();
    let kept = store.create_conversation("helper", None).unwrap().id;
    let doomed = store.create_conversation("retired", None).unwrap().id;
    ran(&store, "helper/kept", kept, 1);
    ran(&store, "retired/daily", doomed, 2);

    store.delete_bot_data("retired").unwrap();
    assert!(store.conversation(doomed).unwrap().is_none());
    // The job is not deleted here: it loses its conversation and its ticket.
    let freed = store.cronjob("retired/daily").unwrap().unwrap();
    assert_eq!((freed.conversation, freed.dedicated), (None, false));
    assert_eq!(freed.last_ticket, None);
    assert!(store.task(2).unwrap().is_none());
    // The other bot keeps its job and its ticket.
    let other = store.cronjob("helper/kept").unwrap().unwrap();
    assert_eq!((other.conversation, other.dedicated), (Some(kept), true));
    assert_eq!(other.last_ticket, Some(1));
    assert_eq!(store.tasks(kept).unwrap().len(), 1);
}

#[test]
fn a_wipe_keeps_the_cron_jobs_and_forgets_their_runs() {
    let store = Store::open(&scratch("wipe").join("veloce.db")).unwrap();
    let conversation = store.create_conversation("helper", None).unwrap().id;
    ran(&store, "helper/daily", conversation, 1);
    store.set_cronjob_missed("helper/daily", 150, None).unwrap();
    store
        .insert_task(2, conversation, "helper", "other", "ask", "question")
        .unwrap();

    store.wipe().unwrap();
    // The job is configuration: it stays as declared, its next run planned.
    let kept = store.cronjob("helper/daily").unwrap().unwrap();
    assert_eq!(kept.schedule, "0 * * * *");
    assert!(kept.enabled);
    assert_eq!(kept.next_run, Some(200));
    // What it ran is forgotten with the rest.
    assert_eq!((kept.conversation, kept.dedicated), (None, false));
    assert_eq!((kept.last_run, kept.last_ticket), (None, None));
    assert_eq!(kept.missed_run, None);
    // No ticket is left, of any kind.
    assert_eq!(store.max_task_id().unwrap(), 0);
    assert!(store.tasks(conversation).unwrap().is_empty());
}

#[test]
fn an_older_database_gains_the_cronjobs_table() {
    let path = scratch("migrate").join("veloce.db");
    // A database from before the cron jobs: the table is not there.
    let store = Store::open(&path).unwrap();
    let old = store.create_conversation("a", None).unwrap().id;
    drop(store);
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch("DROP TABLE cronjobs").unwrap();
    drop(db);
    assert!(columns(&path).is_empty());

    let store = Store::open(&path).unwrap();
    // What the old base held is still there.
    assert_eq!(store.conversation(old).unwrap().unwrap().bot, "a");
    // The table is back with every column, `dedicated` included.
    assert_eq!(columns(&path), COLUMNS);
    // And a job can be written at once, whole.
    let mut daily = job("helper/daily");
    daily.conversation = Some(old);
    daily.dedicated = true;
    store.upsert_cronjob(&daily).unwrap();
    assert_eq!(store.cronjob("helper/daily").unwrap(), Some(daily));
}

#[test]
fn a_cronjobs_table_from_before_dedicated_gains_the_column() {
    let path = scratch("migrate-dedicated").join("veloce.db");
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
    assert!(!columns(&path).contains(&"dedicated".to_owned()));

    let store = Store::open(&path).unwrap();
    // What the old base held is still there.
    assert_eq!(store.conversation(1).unwrap().unwrap().bot, "a");
    // The job written before `dedicated` is read, false by default.
    let old = store.cronjob("helper/old").unwrap().unwrap();
    assert!(!old.dedicated);
    // The column is there, and written like the others.
    assert_eq!(columns(&path), COLUMNS);
    store
        .set_cronjob_conversation("helper/old", 1, true)
        .unwrap();
    assert!(store.cronjob("helper/old").unwrap().unwrap().dedicated);
}

#[test]
fn a_missed_run_is_kept_until_a_run_starts() {
    let store = Store::open(&scratch("missed").join("veloce.db")).unwrap();
    store.upsert_cronjob(&job("helper/daily")).unwrap();
    let missed = || {
        let job = store.cronjob("helper/daily").unwrap().unwrap();
        (job.missed_run, job.missed_why)
    };
    store
        .set_cronjob_missed("helper/daily", 50, Some("no bot"))
        .unwrap();
    // The bot file synced again does not lose it.
    store.upsert_cronjob(&job("helper/daily")).unwrap();
    assert_eq!(missed(), (Some(50), Some("no bot".into())));
    store.set_cronjob_missed("helper/daily", 60, None).unwrap();
    assert_eq!(missed(), (Some(60), None));
    store.set_cronjob_run("helper/daily", 100, 200, 1).unwrap();
    assert_eq!(missed(), (None, None));
}
