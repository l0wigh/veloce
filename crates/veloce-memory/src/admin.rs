//! Actual deletion, reset, backup and restore.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use veloce_proto::{CronJob, Message};

use crate::Result;
use crate::sqlite::{
    CRONJOB_COLUMNS, Lock, Store, chat_key, cronjob, overlap_name, searchable, split_line, text,
};
use crate::usage::{self, UsageRow};

/// Content of the database, as exported. The numbers are kept: summaries and
/// `recall` cite them.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dump {
    pub conversations: Vec<(i64, String, Option<String>, String, i64)>,
    pub messages: Vec<(i64, String, String, i64, i64)>,
    pub summaries: Vec<(String, String, i64)>,
    pub memories: Vec<(i64, String, String, bool, i64)>,
    /// (id, path, author, content, date)
    pub skill_versions: Vec<(i64, String, String, String, i64)>,
    /// Absent from packs and from older exports.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub usage: Vec<UsageRow>,
    /// (conversation, level), for those that have their own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reasoning: Vec<(i64, String)>,
    /// (conversation, provider, model), for those that have their own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<(i64, String, String)>,
    /// (conversation, plan mode on, JSON of the plan state), for those that
    /// have either. The file of a plan is in the project: it is not exported.
    /// Absent from older exports.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plans: Vec<(i64, bool, Option<String>)>,
    /// Conversations in copilot mode. Absent from older exports.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub copilot: Vec<i64>,
    /// (conversation key, call id, trace, date). Absent from older exports.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub traces: Vec<(String, String, String, i64)>,
    /// (conversation key, id of the message it hangs on, event, date).
    /// Absent from older exports.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<(String, i64, String, i64)>,
    /// Files cited by the results of `show_image` and `show_html` of these
    /// conversations. Filled and restored by the caller, which owns the cache:
    /// the database knows nothing of them. Not in packs; absent from older
    /// exports.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<DumpFile>,
    /// (conversation, read at, last turn ended at). Not in packs; absent from
    /// older exports, like all that follows.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reads: Vec<(i64, Option<i64>, Option<i64>)>,
    /// Background tickets, whatever their state: one that ran is `interrupted`
    /// when the server starts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tasks: Vec<DumpTask>,
    /// Cron jobs with what the bot files do not say: enabled, conversation,
    /// last and next run.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cronjobs: Vec<CronJob>,
}

/// A row of `tasks`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DumpTask {
    pub id: i64,
    pub conversation: i64,
    pub caller: String,
    pub target: String,
    pub kind: Option<String>,
    pub input: Option<String>,
    pub state: Option<String>,
    pub result: Option<String>,
    pub is_error: Option<bool>,
    pub created: Option<i64>,
    pub ended: Option<i64>,
}

/// A file shown to the human, kept so that its id stays valid after an import.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DumpFile {
    /// SHA-256 of the content, as in the cache.
    pub id: String,
    pub name: String,
    /// `image` or `artifact` (shown by a bot), or `upload` (sent by the human).
    pub kind: String,
    /// Content in base64.
    pub data: String,
}

/// Replaces each `#<old>` cited in a summary with the new number.
fn renumber(summary: &str, ids: &BTreeMap<i64, i64>) -> String {
    let mut parts = summary.split('#');
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let digits = part.len() - part.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        out.push('#');
        match part[..digits].parse::<i64>().ok().and_then(|n| ids.get(&n)) {
            Some(new) => out.push_str(&format!("{new}{}", &part[digits..])),
            None => out.push_str(part),
        }
    }
    out
}

/// Bots whose memory an archive key holds: the owner (except for a
/// conversation, known from its table) then the bots that were called upon,
/// whatever the thread.
fn participants(key: &str) -> Vec<&str> {
    let tail = if key.starts_with("chat#") {
        key.split_once('/').map_or("", |(_, rest)| rest)
    } else {
        // `room:<room>:<folder>:<bot>/…`: the folder may contain `/` and `:`.
        key.rsplit_once(':').map_or("", |(_, rest)| rest)
    };
    tail.split('/')
        .map(|line| split_line(line).0)
        .filter(|p| !p.is_empty())
        .collect()
}

/// Key locked by the session that writes under `key`.
fn root(key: &str) -> &str {
    if key.starts_with("chat#") {
        return key.split('/').next().unwrap_or(key);
    }
    match key.rsplit_once(':') {
        Some((head, tail)) => &key[..head.len() + 1 + tail.find('/').unwrap_or(tail.len())],
        None => key,
    }
}

fn keys(db: &Connection) -> Result<Vec<String>> {
    let mut statement = db
        .prepare("SELECT conv FROM messages UNION SELECT conv FROM summaries")
        .map_err(text)?;
    let rows = statement.query_map([], |r| r.get(0)).map_err(text)?;
    rows.collect::<rusqlite::Result<_>>().map_err(text)
}

fn drop_key(db: &Connection, key: &str) -> rusqlite::Result<()> {
    db.execute(
        "DELETE FROM messages_fts WHERE rowid IN (SELECT id FROM messages WHERE conv = ?1)",
        [key],
    )?;
    db.execute("DELETE FROM messages WHERE conv = ?1", [key])?;
    db.execute("DELETE FROM summaries WHERE conv = ?1", [key])?;
    db.execute("DELETE FROM traces WHERE conv = ?1", [key])?;
    db.execute("DELETE FROM notes WHERE conv = ?1", [key])?;
    Ok(())
}

fn set_level(db: &Connection, id: i64, level: &str) -> Result<()> {
    db.execute(
        "UPDATE conversations SET reasoning = ?1 WHERE id = ?2",
        params![level, id],
    )
    .map(drop)
    .map_err(text)
}

fn put_model(db: &Connection, id: i64, provider: &str, model: &str) -> Result<()> {
    db.execute(
        "UPDATE conversations SET provider = ?1, model = ?2 WHERE id = ?3",
        params![provider, model, id],
    )
    .map(drop)
    .map_err(text)
}

fn put_plan(db: &Connection, id: i64, mode: bool, state: &Option<String>) -> Result<()> {
    db.execute(
        "UPDATE conversations SET plan = ?1, plan_state = ?2 WHERE id = ?3",
        params![mode, state, id],
    )
    .map(drop)
    .map_err(text)
}

fn put_copilot(db: &Connection, id: i64) -> Result<()> {
    db.execute("UPDATE conversations SET copilot = 1 WHERE id = ?1", [id])
        .map(drop)
        .map_err(text)
}

/// The figures outlive the conversation; its number may be given again.
fn detach_usage(db: &Connection, id: i64) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE usage SET conversation = NULL WHERE conversation = ?1",
        [id],
    )
    .map(drop)
}

/// The number of a conversation may be given again: a cron job that wrote in
/// it has none anymore, and its tickets go.
fn detach_runs(db: &Connection, id: i64) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE cronjobs SET conversation = NULL, dedicated = 0 WHERE conversation = ?1",
        [id],
    )?;
    // So may the number of a ticket, once the server starts again: no job
    // keeps the one of a ticket that goes.
    db.execute(
        "UPDATE cronjobs SET last_ticket = NULL
         WHERE last_ticket IN (SELECT id FROM tasks WHERE conversation = ?1)",
        [id],
    )?;
    db.execute("DELETE FROM tasks WHERE conversation = ?1", [id])
        .map(drop)
}

/// Without this, the deleted text would remain readable in the file.
fn erase(db: &Connection) -> Result<()> {
    db.execute_batch(
        "INSERT INTO messages_fts(messages_fts) VALUES ('optimize');
         INSERT INTO memories_fts(memories_fts) VALUES ('optimize');
         VACUUM;",
    )
    .map_err(text)?;
    let busy: i64 = db
        .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0))
        .map_err(text)?;
    if busy != 0 {
        return Err(veloce_i18n::t!("memory.traces_remain"));
    }
    Ok(())
}

fn all<T>(
    db: &Connection,
    sql: &str,
    row: impl FnMut(&rusqlite::Row) -> rusqlite::Result<T>,
) -> Result<Vec<T>> {
    let mut statement = db.prepare(sql).map_err(text)?;
    let rows = statement.query_map([], row).map_err(text)?;
    rows.collect::<rusqlite::Result<_>>().map_err(text)
}

impl Store {
    /// Reserves every known conversation: fails if one of them is open.
    pub fn claim_all(&self) -> Result<Vec<Lock>> {
        let entries = match std::fs::read_dir(&self.locks) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e.to_string()),
        };
        entries
            .map(|entry| {
                let path = entry.map_err(|e| e.to_string())?.path();
                let file = File::open(path).map_err(|e| e.to_string())?;
                file.try_lock()
                    .map_err(|_| veloce_i18n::t!("memory.conversation_open"))?;
                Ok(Lock(file))
            })
            .collect()
    }

    /// Erases a conversation and the memory of the bots it called upon. Its
    /// tickets go with it and the cron jobs that wrote in it are detached:
    /// its number may be given again.
    pub fn delete_conversation(&self, id: i64) -> Result<()> {
        if self.conversation(id)?.is_none() {
            return Err(veloce_i18n::t!("memory.conversation_not_found", id = id));
        }
        let key = chat_key(id);
        let _lock = self.claim(&key)?;
        let db = self.lock();
        let tx = db.unchecked_transaction().map_err(text)?;
        for other in keys(&tx)? {
            if root(&other) == key {
                drop_key(&tx, &other).map_err(text)?;
            }
        }
        tx.execute("DELETE FROM traces WHERE conv = ?1", [&key])
            .map_err(text)?;
        tx.execute("DELETE FROM notes WHERE conv = ?1", [&key])
            .map_err(text)?;
        tx.execute("DELETE FROM conversations WHERE id = ?1", [id])
            .map_err(text)?;
        detach_usage(&tx, id).map_err(text)?;
        detach_runs(&tx, id).map_err(text)?;
        tx.commit().map_err(text)?;
        erase(&db)
    }

    /// Changes the folder of a closed conversation; `None` for the default.
    pub fn set_folder(&self, id: i64, folder: Option<&str>) -> Result<()> {
        let _lock = self.claim(&chat_key(id))?;
        let changed = self
            .lock()
            .execute(
                "UPDATE conversations SET folder = ?1 WHERE id = ?2",
                rusqlite::params![folder, id],
            )
            .map_err(text)?;
        if changed == 0 {
            return Err(veloce_i18n::t!("memory.conversation_not_found", id = id));
        }
        Ok(())
    }

    /// Changes the provider and model of a closed conversation; `None` for the bot's.
    pub fn set_model(&self, id: i64, model: Option<(&str, &str)>) -> Result<()> {
        let _lock = self.claim(&chat_key(id))?;
        let changed = self
            .lock()
            .execute(
                "UPDATE conversations SET provider = ?1, model = ?2 WHERE id = ?3",
                rusqlite::params![model.map(|m| m.0), model.map(|m| m.1), id],
            )
            .map_err(text)?;
        if changed == 0 {
            return Err(veloce_i18n::t!("memory.conversation_not_found", id = id));
        }
        Ok(())
    }

    /// Conversations of the bot, and those where it was called upon.
    pub fn conversations_involving(&self, bot: &str) -> Result<BTreeSet<i64>> {
        let mut ids: BTreeSet<i64> = self
            .conversations()?
            .into_iter()
            .filter(|c| c.bot == bot)
            .map(|c| c.id)
            .collect();
        for key in keys(&self.lock())? {
            if participants(&key).contains(&bot) {
                let id = root(&key).strip_prefix("chat#");
                ids.extend(id.and_then(|id| id.parse::<i64>().ok()));
            }
        }
        Ok(ids)
    }

    /// Erases the conversations and memories of a bot, including what it
    /// remembered when others called upon it. The tickets of its conversations
    /// go with them and the cron jobs that wrote there are detached; the jobs
    /// of the bot itself are left to the caller.
    pub fn delete_bot_data(&self, bot: &str) -> Result<()> {
        let own: Vec<i64> = self
            .conversations()?
            .into_iter()
            .filter(|c| c.bot == bot)
            .map(|c| c.id)
            .collect();
        let own_keys: BTreeSet<String> = own.iter().map(|id| chat_key(*id)).collect();
        let all_keys = keys(&self.lock())?;
        let doomed: Vec<&String> = all_keys
            .iter()
            .filter(|k| own_keys.contains(root(k)) || participants(k).contains(&bot))
            .collect();
        let _locks: Vec<Lock> = doomed
            .iter()
            .map(|k| root(k))
            .chain(own_keys.iter().map(String::as_str))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .map(|k| self.claim(k))
            .collect::<Result<_>>()?;

        let db = self.lock();
        let tx = db.unchecked_transaction().map_err(text)?;
        for key in doomed {
            drop_key(&tx, key).map_err(text)?;
        }
        for id in own {
            tx.execute("DELETE FROM traces WHERE conv = ?1", [chat_key(id)])
                .map_err(text)?;
            tx.execute("DELETE FROM notes WHERE conv = ?1", [chat_key(id)])
                .map_err(text)?;
            tx.execute("DELETE FROM conversations WHERE id = ?1", [id])
                .map_err(text)?;
            detach_usage(&tx, id).map_err(text)?;
            detach_runs(&tx, id).map_err(text)?;
        }
        let scope = format!("bot:{bot}");
        tx.execute(
            "DELETE FROM memories_fts WHERE rowid IN (SELECT id FROM memories WHERE scope = ?1)",
            [&scope],
        )
        .map_err(text)?;
        tx.execute("DELETE FROM memories WHERE scope = ?1", [&scope])
            .map_err(text)?;
        tx.commit().map_err(text)?;
        erase(&db)
    }

    /// Empties the database. The caller holds the locks of `claim_all`.
    /// The cron jobs are configuration: they stay, without what they ran.
    pub fn wipe(&self) -> Result<()> {
        let db = self.lock();
        db.execute_batch(
            "BEGIN;
             DELETE FROM conversations; DELETE FROM messages; DELETE FROM messages_fts;
             DELETE FROM summaries; DELETE FROM traces; DELETE FROM notes; DELETE FROM memories; DELETE FROM memories_fts;
             DELETE FROM skill_versions; DELETE FROM usage;
             DELETE FROM devices; DELETE FROM pairings; DELETE FROM pairing_guard;
             DELETE FROM tasks;
             UPDATE cronjobs
             SET conversation = NULL, dedicated = 0, last_run = NULL, last_ticket = NULL,
                 missed_run = NULL, missed_why = NULL;
             COMMIT;",
        )
        .map_err(text)?;
        erase(&db)
    }

    pub fn dump(&self) -> Result<Dump> {
        let db = self.lock();
        // A single snapshot, even if a conversation writes during the export.
        let tx = db.unchecked_transaction().map_err(text)?;
        Ok(Dump {
            conversations: all(
                &tx,
                "SELECT id, bot, folder, title, updated FROM conversations ORDER BY id",
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )?,
            messages: all(
                &tx,
                "SELECT id, conv, body, active, created FROM messages ORDER BY id",
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )?,
            summaries: all(&tx, "SELECT conv, text, upto FROM summaries", |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })?,
            memories: all(
                &tx,
                "SELECT id, scope, text, pinned, created FROM memories ORDER BY id",
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )?,
            skill_versions: all(
                &tx,
                "SELECT id, path, author, content, created FROM skill_versions ORDER BY id",
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )?,
            usage: usage::rows(&tx)?,
            reasoning: all(
                &tx,
                "SELECT id, reasoning FROM conversations WHERE reasoning IS NOT NULL ORDER BY id",
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?,
            models: all(
                &tx,
                "SELECT id, provider, model FROM conversations
                 WHERE provider IS NOT NULL AND model IS NOT NULL ORDER BY id",
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?,
            plans: all(
                &tx,
                "SELECT id, plan, plan_state FROM conversations
                 WHERE plan OR plan_state IS NOT NULL ORDER BY id",
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?,
            copilot: all(
                &tx,
                "SELECT id FROM conversations WHERE copilot ORDER BY id",
                |r| r.get(0),
            )?,
            traces: all(
                &tx,
                "SELECT conv, call_id, body, created FROM traces ORDER BY id",
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )?,
            notes: all(
                &tx,
                "SELECT conv, anchor, body, created FROM notes ORDER BY id",
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )?,
            files: Vec::new(),
            reads: all(
                &tx,
                "SELECT id, read_at, turn_ended_at FROM conversations
                 WHERE read_at IS NOT NULL OR turn_ended_at IS NOT NULL ORDER BY id",
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?,
            tasks: all(
                &tx,
                "SELECT id, conversation, caller, target, kind, input, state, result,
                        is_error, created, ended
                 FROM tasks ORDER BY id",
                |r| {
                    Ok(DumpTask {
                        id: r.get(0)?,
                        conversation: r.get(1)?,
                        caller: r.get(2)?,
                        target: r.get(3)?,
                        kind: r.get(4)?,
                        input: r.get(5)?,
                        state: r.get(6)?,
                        result: r.get(7)?,
                        is_error: r.get(8)?,
                        created: r.get(9)?,
                        ended: r.get(10)?,
                    })
                },
            )?,
            cronjobs: all(
                &tx,
                &format!("SELECT {CRONJOB_COLUMNS} FROM cronjobs ORDER BY id"),
                cronjob,
            )?,
        })
    }

    /// No conversation and no memory.
    pub fn is_empty(&self) -> Result<bool> {
        self.lock()
            .query_row(
                "SELECT NOT EXISTS(SELECT 1 FROM conversations)
                 AND NOT EXISTS(SELECT 1 FROM messages) AND NOT EXISTS(SELECT 1 FROM memories)",
                [],
                |r| r.get(0),
            )
            .map_err(text)
    }

    /// Adds to a database in use, renumbering everything; a memory already
    /// present is not duplicated. In a single transaction.
    pub fn merge(&self, dump: &Dump) -> Result<()> {
        let db = self.lock();
        let tx = db.unchecked_transaction().map_err(text)?;
        let mut keys = BTreeMap::new();
        for (old, bot, folder, title, updated) in &dump.conversations {
            tx.execute(
                "INSERT INTO conversations(bot, folder, title, updated) VALUES (?1, ?2, ?3, ?4)",
                params![bot, folder, title, updated],
            )
            .map_err(text)?;
            let new = tx.last_insert_rowid();
            keys.insert(chat_key(*old), chat_key(new));
            if let Some((_, level)) = dump.reasoning.iter().find(|r| r.0 == *old) {
                set_level(&tx, new, level)?;
            }
            if let Some((_, provider, model)) = dump.models.iter().find(|m| m.0 == *old) {
                put_model(&tx, new, provider, model)?;
            }
            if let Some((_, mode, state)) = dump.plans.iter().find(|p| p.0 == *old) {
                put_plan(&tx, new, *mode, state)?;
            }
            if dump.copilot.contains(old) {
                put_copilot(&tx, new)?;
            }
        }
        let moved = |key: &str| {
            let new = keys.get(root(key)).ok_or_else(|| {
                let key = format!("{key:?}");
                veloce_i18n::t!("memory.key_without_conversation", key = key)
            })?;
            Ok::<_, String>(format!("{new}{}", &key[root(key).len()..]))
        };
        let mut ids = BTreeMap::new();
        let mut messages: Vec<_> = dump.messages.iter().collect();
        messages.sort_by_key(|m| m.0);
        for (old, key, body, active, created) in messages {
            let message: Message = serde_json::from_str(body).map_err(|e| e.to_string())?;
            tx.execute(
                "INSERT INTO messages(conv, body, active, created) VALUES (?1, ?2, ?3, ?4)",
                params![moved(key)?, body, active, created],
            )
            .map_err(text)?;
            let new = tx.last_insert_rowid();
            tx.execute(
                "INSERT INTO messages_fts(rowid, text) VALUES (?1, ?2)",
                params![new, searchable(&message)],
            )
            .map_err(text)?;
            ids.insert(*old, new);
        }
        for (key, summary, upto) in &dump.summaries {
            let upto = ids.range(..=*upto).next_back().map_or(0, |(_, new)| *new);
            tx.execute(
                "INSERT INTO summaries(conv, text, upto) VALUES (?1, ?2, ?3)",
                params![moved(key)?, renumber(summary, &ids), upto],
            )
            .map_err(text)?;
        }
        for (key, call_id, body, created) in &dump.traces {
            tx.execute(
                "INSERT INTO traces(conv, call_id, body, created) VALUES (?1, ?2, ?3, ?4)",
                params![moved(key)?, call_id, body, created],
            )
            .map_err(text)?;
        }
        for (key, anchor, body, created) in &dump.notes {
            // A note whose message is not in the export has nothing to show on.
            let Some(anchor) = ids.get(anchor) else {
                continue;
            };
            tx.execute(
                "INSERT INTO notes(conv, anchor, body, created) VALUES (?1, ?2, ?3, ?4)",
                params![moved(key)?, anchor, body, created],
            )
            .map_err(text)?;
        }
        for (_, scope, memory, pinned, created) in &dump.memories {
            let added = tx
                .execute(
                    "INSERT INTO memories(scope, text, pinned, created)
                     SELECT ?1, ?2, ?3, ?4 WHERE NOT EXISTS
                     (SELECT 1 FROM memories WHERE scope = ?1 AND text = ?2)",
                    params![scope, memory, pinned, created],
                )
                .map_err(text)?;
            if added == 1 {
                tx.execute(
                    "INSERT INTO memories_fts(rowid, text) VALUES (?1, ?2)",
                    params![tx.last_insert_rowid(), memory],
                )
                .map_err(text)?;
            }
        }
        tx.commit().map_err(text)
    }

    /// Restores into an empty database, in a single transaction.
    pub fn restore(&self, dump: &Dump) -> Result<()> {
        if !self.is_empty()? {
            return Err(veloce_i18n::t!("memory.database_not_empty"));
        }
        let db = self.lock();
        let tx = db.unchecked_transaction().map_err(text)?;
        tx.execute("DELETE FROM skill_versions", []).map_err(text)?;
        for c in &dump.conversations {
            tx.execute(
                "INSERT INTO conversations(id, bot, folder, title, updated)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![c.0, c.1, c.2, c.3, c.4],
            )
            .map_err(text)?;
        }
        for (id, level) in &dump.reasoning {
            set_level(&tx, *id, level)?;
        }
        for (id, provider, model) in &dump.models {
            put_model(&tx, *id, provider, model)?;
        }
        for (id, mode, state) in &dump.plans {
            put_plan(&tx, *id, *mode, state)?;
        }
        for id in &dump.copilot {
            put_copilot(&tx, *id)?;
        }
        for (id, read, ended) in &dump.reads {
            tx.execute(
                "UPDATE conversations SET read_at = ?1, turn_ended_at = ?2 WHERE id = ?3",
                params![read, ended, id],
            )
            .map_err(text)?;
        }
        // Without a conversation, a ticket here belongs to nothing.
        tx.execute("DELETE FROM tasks", []).map_err(text)?;
        for t in &dump.tasks {
            tx.execute(
                "INSERT INTO tasks(id, conversation, caller, target, kind, input, state,
                                   result, is_error, created, ended)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    t.id,
                    t.conversation,
                    t.caller,
                    t.target,
                    t.kind,
                    t.input,
                    t.state,
                    t.result,
                    t.is_error,
                    t.created,
                    t.ended
                ],
            )
            .map_err(text)?;
        }
        // The same job may be here already, synced from its bot file.
        for j in &dump.cronjobs {
            tx.execute(
                &format!(
                    "INSERT OR REPLACE INTO cronjobs({CRONJOB_COLUMNS})
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)"
                ),
                params![
                    j.id,
                    j.bot,
                    j.name,
                    j.schedule,
                    j.prompt,
                    j.conversation,
                    j.enabled,
                    j.catch_up,
                    overlap_name(j.on_overlap),
                    j.last_run,
                    j.next_run,
                    j.last_ticket,
                    j.dedicated,
                    j.title,
                    j.missed_run,
                    j.missed_why
                ],
            )
            .map_err(text)?;
        }
        for m in &dump.messages {
            let message: Message = serde_json::from_str(&m.2).map_err(|e| e.to_string())?;
            tx.execute(
                "INSERT INTO messages(id, conv, body, active, created) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![m.0, m.1, m.2, m.3, m.4],
            )
            .map_err(text)?;
            tx.execute(
                "INSERT INTO messages_fts(rowid, text) VALUES (?1, ?2)",
                params![m.0, searchable(&message)],
            )
            .map_err(text)?;
        }
        for s in &dump.summaries {
            tx.execute(
                "INSERT INTO summaries(conv, text, upto) VALUES (?1, ?2, ?3)",
                params![s.0, s.1, s.2],
            )
            .map_err(text)?;
        }
        for t in &dump.traces {
            tx.execute(
                "INSERT INTO traces(conv, call_id, body, created) VALUES (?1, ?2, ?3, ?4)",
                params![t.0, t.1, t.2, t.3],
            )
            .map_err(text)?;
        }
        for n in &dump.notes {
            tx.execute(
                "INSERT INTO notes(conv, anchor, body, created) VALUES (?1, ?2, ?3, ?4)",
                params![n.0, n.1, n.2, n.3],
            )
            .map_err(text)?;
        }
        for m in &dump.memories {
            tx.execute(
                "INSERT INTO memories(id, scope, text, pinned, created) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![m.0, m.1, m.2, m.3, m.4],
            )
            .map_err(text)?;
            tx.execute(
                "INSERT INTO memories_fts(rowid, text) VALUES (?1, ?2)",
                params![m.0, m.2],
            )
            .map_err(text)?;
        }
        for v in &dump.skill_versions {
            tx.execute(
                "INSERT INTO skill_versions(id, path, author, content, created)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![v.0, v.1, v.2, v.3, v.4],
            )
            .map_err(text)?;
        }
        // A turn already here is replaced: restoring must not count it twice.
        for turn in dump.usage.iter().map(|u| &u.turn).collect::<BTreeSet<_>>() {
            tx.execute("DELETE FROM usage WHERE turn = ?1", [turn])
                .map_err(text)?;
        }
        for row in &dump.usage {
            usage::insert(&tx, row).map_err(text)?;
        }
        tx.commit().map_err(text)
    }
}
