use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use rusqlite::{Connection, OptionalExtension, Row, params, params_from_iter};
use veloce_proto::{
    ContentPart, Conversation, CronJob, Effort, Event, GoalState, Message, Overlap, PlanState,
    Role, TaskInfo, TaskState, Trace,
};

use crate::usage::Sum;
use crate::{Memory, MemoryStore, Result};

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS conversations(
    id INTEGER PRIMARY KEY,
    bot TEXT NOT NULL,
    folder TEXT,
    title TEXT NOT NULL DEFAULT '',
    updated INTEGER NOT NULL DEFAULT 0,
    reasoning TEXT,
    provider TEXT,
    model TEXT,
    plan INTEGER NOT NULL DEFAULT 0,
    -- JSON of a `PlanState`: where the plan stands. NULL without a plan.
    plan_state TEXT,
    -- JSON of a `GoalState`: the goal given to the bot. NULL without one.
    goal_state TEXT,
    -- Milliseconds: when the human last read the conversation, and when the
    -- last turn of the bot ended. NULL: never. Unread if the turn is later.
    read_at INTEGER,
    turn_ended_at INTEGER,
    copilot INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS messages(
    id INTEGER PRIMARY KEY,
    conv TEXT NOT NULL,
    body TEXT NOT NULL,
    -- 0 once the conversation is started over; the row stays in the archive.
    active INTEGER NOT NULL DEFAULT 1,
    created INTEGER NOT NULL DEFAULT (unixepoch()));
CREATE INDEX IF NOT EXISTS messages_conv ON messages(conv, active, id);
CREATE VIRTUAL TABLE IF NOT EXISTS messages_fts USING fts5(text);
CREATE TABLE IF NOT EXISTS traces(
    id INTEGER PRIMARY KEY,
    conv TEXT NOT NULL,
    call_id TEXT NOT NULL,
    body TEXT NOT NULL,
    created INTEGER NOT NULL DEFAULT (unixepoch()));
CREATE INDEX IF NOT EXISTS traces_conv ON traces(conv);
CREATE TABLE IF NOT EXISTS notes(
    id INTEGER PRIMARY KEY,
    conv TEXT NOT NULL,
    -- Id of the last message of the turn the note belongs to.
    anchor INTEGER NOT NULL,
    body TEXT NOT NULL,
    created INTEGER NOT NULL DEFAULT (unixepoch()));
CREATE INDEX IF NOT EXISTS notes_conv ON notes(conv);
CREATE TABLE IF NOT EXISTS skill_versions(
    id INTEGER PRIMARY KEY,
    path TEXT NOT NULL,
    author TEXT NOT NULL,
    content TEXT NOT NULL,
    created INTEGER NOT NULL DEFAULT (unixepoch()));
CREATE TABLE IF NOT EXISTS summaries(conv TEXT PRIMARY KEY, text TEXT NOT NULL, upto INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS memories(
    id INTEGER PRIMARY KEY,
    scope TEXT NOT NULL,
    text TEXT NOT NULL,
    pinned INTEGER NOT NULL,
    created INTEGER NOT NULL DEFAULT (unixepoch()));
CREATE VIRTUAL TABLE IF NOT EXISTS memories_fts USING fts5(text);
CREATE TABLE IF NOT EXISTS usage(
    id INTEGER PRIMARY KEY,
    created INTEGER NOT NULL,
    turn TEXT NOT NULL,
    bot TEXT NOT NULL,
    provider TEXT NOT NULL,
    model TEXT NOT NULL,
    purpose TEXT NOT NULL,
    conversation INTEGER,
    room TEXT,
    caller TEXT,
    input INTEGER NOT NULL,
    output INTEGER NOT NULL,
    cache_read INTEGER NOT NULL,
    cache_write INTEGER NOT NULL,
    cost_microusd INTEGER);
CREATE TABLE IF NOT EXISTS tasks(
    id INTEGER PRIMARY KEY,
    conversation INTEGER NOT NULL,
    caller TEXT NOT NULL,
    target TEXT NOT NULL,
    kind TEXT,
    input TEXT,
    state TEXT,
    result TEXT NULL,
    is_error INTEGER NULL,
    created INTEGER,
    ended INTEGER NULL,
    answer TEXT NULL);
CREATE INDEX IF NOT EXISTS tasks_conv ON tasks(conversation, id);
CREATE TABLE IF NOT EXISTS cronjobs(
    id TEXT PRIMARY KEY,
    bot TEXT NOT NULL,
    name TEXT NOT NULL,
    schedule TEXT NOT NULL,
    prompt TEXT NOT NULL,
    conversation INTEGER,
    enabled INTEGER NOT NULL DEFAULT 1,
    catch_up INTEGER NOT NULL DEFAULT 0,
    on_overlap TEXT NOT NULL DEFAULT 'skip',
    last_run INTEGER,
    next_run INTEGER,
    last_ticket INTEGER,
    dedicated INTEGER NOT NULL DEFAULT 0,
    title TEXT,
    missed_run INTEGER,
    missed_why TEXT);
";

pub struct Store {
    db: Mutex<Connection>,
    pub(crate) locks: PathBuf,
    /// Today's spending, as far as it was added up.
    pub(crate) spent: Mutex<Sum>,
}

/// Error of [`Store::claim`] when someone else holds the conversation.
pub const ALREADY_OPEN: &str = "this conversation is already open elsewhere";

/// Keeps a conversation open; releases it when dropped.
#[derive(Debug)]
pub struct Lock(#[allow(dead_code)] pub(crate) File);

#[derive(Debug, Clone, PartialEq)]
pub struct SkillVersion {
    pub author: String,
    pub content: String,
}

/// Summary, then the messages with their id.
pub type Saved = (Option<String>, Vec<(i64, Message)>);

pub(crate) fn text(e: rusqlite::Error) -> String {
    format!("memory database: {e}")
}

/// Each word is searched as is: FTS5 syntax never comes from the model.
fn fts_query(query: &str) -> String {
    query
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| format!("\"{w}\""))
        .collect::<Vec<_>>()
        .join(" OR ")
}

fn marks(n: usize) -> String {
    vec!["?"; n].join(",")
}

fn memory(row: &Row) -> rusqlite::Result<Memory> {
    Ok(Memory {
        id: row.get(0)?,
        scope: row.get(1)?,
        text: row.get(2)?,
        pinned: row.get(3)?,
    })
}

const CHAT: &str = "chat#";

/// Key under which the messages of a conversation are archived.
pub fn chat_key(id: i64) -> String {
    format!("{CHAT}{id}")
}

/// Between a bot called on and the thread it is called in: in no bot name.
const THREAD: char = '~';

/// What names one conversation of a bot called on: the bot alone for the usual
/// one, `<bot>~<thread>` for a named one.
pub fn line_key(bot: &str, thread: Option<&str>) -> String {
    match thread {
        Some(thread) => format!("{bot}{THREAD}{thread}"),
        None => bot.to_owned(),
    }
}

/// The bot of a [`line_key`], and its thread.
pub fn split_line(line: &str) -> (&str, Option<&str>) {
    match line.split_once(THREAD) {
        Some((bot, thread)) => (bot, Some(thread)),
        None => (line, None),
    }
}

/// Longest preview, in characters.
const PREVIEW: usize = 100;

/// What [`conversation`] reads; `preview` is the last message that has text.
const SELECT: &str = "SELECT c.id, c.bot, c.folder, c.title, c.updated, c.reasoning,
    c.provider, c.model, c.plan, c.plan_state,
    (SELECT substr(json_extract(p.value, '$.text'), 1, 400)
     FROM messages m, json_each(m.body, '$.content') p
     WHERE m.conv = 'chat#' || c.id AND m.active = 1
       AND json_extract(p.value, '$.type') = 'text'
       AND trim(json_extract(p.value, '$.text')) <> ''
       AND json_extract(p.value, '$.text') NOT LIKE 'Attached file: /%'
     ORDER BY m.id DESC LIMIT 1),
    -- A series of `ask_user` that succeeded after the last message of the human
    -- (`ask_user` ends the turn, so nothing but its result can follow).
    -- The last message of the human depends on `c` alone, never on `m`: it is
    -- then looked for once, not again for each message of a long turn.
    EXISTS (SELECT 1 FROM messages m, json_each(m.body, '$.content') p
     WHERE m.conv = 'chat#' || c.id AND m.active = 1
       AND m.id > COALESCE((SELECT u.id FROM messages u
                            WHERE u.conv = 'chat#' || c.id AND u.active = 1
                              AND json_extract(u.body, '$.role') = 'user'
                            ORDER BY u.id DESC LIMIT 1), 0)
       AND instr(m.body, '\"ask_user\"') > 0
       AND json_extract(p.value, '$.type') = 'tool_call'
       AND json_extract(p.value, '$.name') = 'ask_user'
       AND EXISTS (SELECT 1 FROM messages r, json_each(r.body, '$.content') q
                   WHERE r.conv = m.conv AND r.active = 1 AND r.id > m.id
                     AND json_extract(q.value, '$.type') = 'tool_result'
                     AND json_extract(q.value, '$.call_id') = json_extract(p.value, '$.id')
                     AND NOT json_extract(q.value, '$.is_error'))),
    c.goal_state,
    COALESCE(c.turn_ended_at, 0) > COALESCE(c.read_at, 0),
    c.copilot
    FROM conversations c";

/// On one line.
fn preview(text: &str) -> Option<String> {
    let line = text
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    Some(line.chars().take(PREVIEW).collect()).filter(|l: &String| !l.is_empty())
}

fn conversation(row: &Row) -> rusqlite::Result<Conversation> {
    Ok(Conversation {
        id: row.get(0)?,
        bot: row.get(1)?,
        folder: row.get(2)?,
        title: row.get(3)?,
        updated_at: Some(row.get(4)?).filter(|t| *t > 0),
        // A level this version does not know is ignored.
        reasoning: row
            .get::<_, Option<String>>(5)?
            .and_then(|r| r.parse().ok()),
        provider: row.get(6)?,
        model: row.get(7)?,
        plan: row.get(8)?,
        // A state this version cannot read is no plan.
        plan_state: row
            .get::<_, Option<String>>(9)?
            .and_then(|s| serde_json::from_str(&s).ok()),
        preview: row.get::<_, Option<String>>(10)?.and_then(|t| preview(&t)),
        state: None,
        awaiting_answer: row.get(11)?,
        // A state this version cannot read is no goal.
        goal_state: row
            .get::<_, Option<String>>(12)?
            .and_then(|s| serde_json::from_str(&s).ok()),
        unread: row.get(13)?,
        copilot: row.get(14)?,
    })
}

/// Milliseconds since the epoch.
fn now_ms() -> i64 {
    std::time::UNIX_EPOCH
        .elapsed()
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// Columns added since the table was first created.
fn upgrade(db: &Connection) -> rusqlite::Result<()> {
    for (column, kind) in [
        ("reasoning", "TEXT"),
        ("provider", "TEXT"),
        ("model", "TEXT"),
        ("plan", "INTEGER NOT NULL DEFAULT 0"),
        ("plan_state", "TEXT"),
        ("goal_state", "TEXT"),
        ("read_at", "INTEGER"),
        ("turn_ended_at", "INTEGER"),
        ("copilot", "INTEGER NOT NULL DEFAULT 0"),
    ] {
        let present = || {
            db.query_row(
                "SELECT COUNT(*) > 0 FROM pragma_table_info('conversations') WHERE name = ?1",
                [column],
                |r| r.get::<_, bool>(0),
            )
        };
        if present()? {
            continue;
        }
        let add = format!("ALTER TABLE conversations ADD COLUMN {column} {kind}");
        match db.execute(&add, []) {
            // Another process may have added it meanwhile.
            Err(e) if !present()? => return Err(e),
            // What exists was read: nothing is unread until a turn ends.
            Ok(_) if column == "read_at" => {
                db.execute("UPDATE conversations SET read_at = ?1", [now_ms()])?;
            }
            _ => {}
        }
    }
    // `cronjobs` gained `dedicated` after its first version.
    let dedicated = || {
        db.query_row(
            "SELECT COUNT(*) > 0 FROM pragma_table_info('cronjobs') WHERE name = 'dedicated'",
            [],
            |r| r.get::<_, bool>(0),
        )
    };
    if !dedicated()? {
        match db.execute(
            "ALTER TABLE cronjobs ADD COLUMN dedicated INTEGER NOT NULL DEFAULT 0",
            [],
        ) {
            // Another process may have added it meanwhile.
            Err(e) if !dedicated()? => return Err(e),
            _ => {}
        }
    }
    // Then `title`.
    let titled = || {
        db.query_row(
            "SELECT COUNT(*) > 0 FROM pragma_table_info('cronjobs') WHERE name = 'title'",
            [],
            |r| r.get::<_, bool>(0),
        )
    };
    if !titled()? {
        match db.execute("ALTER TABLE cronjobs ADD COLUMN title TEXT", []) {
            // Another process may have added it meanwhile.
            Err(e) if !titled()? => return Err(e),
            _ => {}
        }
    }
    // Then the occurrence that did not start.
    for (column, kind) in [("missed_run", "INTEGER"), ("missed_why", "TEXT")] {
        let there = || {
            db.query_row(
                "SELECT COUNT(*) > 0 FROM pragma_table_info('cronjobs') WHERE name = ?1",
                [column],
                |r| r.get::<_, bool>(0),
            )
        };
        if !there()? {
            match db.execute(
                &format!("ALTER TABLE cronjobs ADD COLUMN {column} {kind}"),
                [],
            ) {
                // Another process may have added it meanwhile.
                Err(e) if !there()? => return Err(e),
                _ => {}
            }
        }
    }
    // `tasks` gained the answer still to be given to a turn.
    let answer = || {
        db.query_row(
            "SELECT COUNT(*) > 0 FROM pragma_table_info('tasks') WHERE name = 'answer'",
            [],
            |r| r.get::<_, bool>(0),
        )
    };
    if !answer()? {
        match db.execute("ALTER TABLE tasks ADD COLUMN answer TEXT", []) {
            // Another process may have added it meanwhile.
            Err(e) if !answer()? => return Err(e),
            _ => {}
        }
    }
    Ok(())
}

/// The first versions stored messages under `chat:<folder>:<bot>`.
fn migrate(db: &Connection) -> rusqlite::Result<()> {
    let tx = db.unchecked_transaction()?;
    let old: Vec<String> = tx
        .prepare("SELECT DISTINCT conv FROM messages WHERE active AND conv LIKE 'chat:%'")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for key in old {
        let Some((folder, bot)) = key["chat:".len()..].rsplit_once(':') else {
            continue;
        };
        tx.execute(
            "INSERT INTO conversations(bot, folder, title, updated)
             SELECT ?1, ?2, '(earlier conversation)', MAX(created) FROM messages WHERE conv = ?3",
            params![bot, folder, key],
        )?;
        let new = chat_key(tx.last_insert_rowid());
        // Messages set aside by `--new` stay under the old key.
        tx.execute(
            "UPDATE messages SET conv = ?1 WHERE conv = ?2 AND active",
            params![new, key],
        )?;
        tx.execute(
            "UPDATE summaries SET conv = ?1 WHERE conv = ?2",
            params![new, key],
        )?;
    }
    tx.commit()
}

/// Indexed text of a message: replies and tool results.
pub(crate) fn searchable(message: &Message) -> String {
    serde_json::to_value(&message.content)
        .map(|parts| {
            parts
                .as_array()
                .into_iter()
                .flatten()
                .filter(|p| p["type"] != "reasoning" && p["type"] != "goal_nudge")
                .filter_map(|p| {
                    // Found again with its author: it is not the user's.
                    if p["type"] == "answer" {
                        let (bot, content) = (p["bot"].as_str()?, p["content"].as_str()?);
                        return Some(format!("answer of bot {bot}: {content}"));
                    }
                    p["text"]
                        .as_str()
                        .or(p["content"].as_str())
                        .map(str::to_owned)
                        .or_else(|| p.get("arguments").map(ToString::to_string))
                })
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

fn role_name(role: Role) -> &'static str {
    match role {
        Role::User => "user",
        Role::Assistant => "assistant",
        Role::Tool => "tool",
    }
}

/// The input of a ticket is kept short: it is shown and replayed.
const MAX_INPUT: usize = 2000;

/// `input` cut short, on a char boundary.
fn truncate(input: &str) -> &str {
    let mut end = input.len().min(MAX_INPUT);
    while !input.is_char_boundary(end) {
        end -= 1;
    }
    &input[..end]
}

/// A row of `tasks`, as a [`TaskInfo`]; the input stays in the registry. The
/// column `target` holds a [`line_key`].
fn task(row: &Row<'_>) -> rusqlite::Result<TaskInfo> {
    let state = row.get::<_, Option<String>>(5)?.unwrap_or_default();
    let line: String = row.get(3)?;
    let (target, thread) = split_line(&line);
    Ok(TaskInfo {
        id: row.get(0)?,
        conversation: row.get(1)?,
        caller: row.get(2)?,
        target: target.to_owned(),
        thread: thread.map(str::to_owned),
        kind: row.get::<_, Option<String>>(4)?.unwrap_or_default(),
        state: task_state(&state),
        result: row.get(6)?,
        is_error: row.get(7)?,
        created: row.get::<_, Option<i64>>(8)?.unwrap_or_default(),
        ended: row.get(9)?,
    })
}

/// The state of a ticket, as written in the registry.
fn task_state(name: &str) -> TaskState {
    match name {
        "done" => TaskState::Done,
        "stopped" => TaskState::Stopped,
        "interrupted" => TaskState::Interrupted,
        _ => TaskState::Running,
    }
}

fn task_state_name(state: TaskState) -> &'static str {
    match state {
        TaskState::Running => "running",
        TaskState::Done => "done",
        TaskState::Stopped => "stopped",
        TaskState::Interrupted => "interrupted",
    }
}

/// The columns of `cronjobs`, in the order the `cronjob` mapping reads them.
pub(crate) const CRONJOB_COLUMNS: &str = "id, bot, name, schedule, prompt, conversation, enabled,
    catch_up, on_overlap, last_run, next_run, last_ticket, dedicated, title,
    missed_run, missed_why";

/// A row of `cronjobs`, as a `CronJob`.
pub(crate) fn cronjob(row: &Row<'_>) -> rusqlite::Result<CronJob> {
    // An overlap this version does not know is `skip`.
    let overlap = row.get::<_, String>(8)?;
    Ok(CronJob {
        id: row.get(0)?,
        bot: row.get(1)?,
        name: row.get(2)?,
        schedule: row.get(3)?,
        prompt: row.get(4)?,
        conversation: row.get(5)?,
        enabled: row.get(6)?,
        catch_up: row.get(7)?,
        on_overlap: match overlap.as_str() {
            "allow" => Overlap::Allow,
            _ => Overlap::Skip,
        },
        last_run: row.get(9)?,
        next_run: row.get(10)?,
        last_ticket: row.get(11)?,
        dedicated: row.get(12)?,
        title: row.get(13)?,
        missed_run: row.get(14)?,
        missed_why: row.get(15)?,
    })
}

/// The overlap of a cron job, as written in the registry.
pub(crate) fn overlap_name(overlap: Overlap) -> &'static str {
    match overlap {
        Overlap::Skip => "skip",
        Overlap::Allow => "allow",
    }
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        // Conversations are private: so is the file, from its creation.
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(false);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        options.open(path).map_err(|e| e.to_string())?;

        let connection = Connection::open(path).map_err(text)?;
        connection
            .busy_timeout(std::time::Duration::from_secs(5))
            .map_err(text)?;
        connection
            .pragma_update(None, "journal_mode", "WAL")
            .map_err(text)?;
        connection
            .pragma_update(None, "secure_delete", true)
            .map_err(text)?;
        connection.execute_batch(SCHEMA).map_err(text)?;
        connection
            .execute_batch(crate::devices::SCHEMA)
            .map_err(text)?;
        upgrade(&connection).map_err(text)?;
        migrate(&connection).map_err(text)?;
        Ok(Self {
            db: Mutex::new(connection),
            locks: path.with_file_name("locks"),
            spent: Mutex::default(),
        })
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, Connection> {
        self.db.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn add_skill_version(&self, path: &str, author: &str, content: &str) -> Result<()> {
        self.lock()
            .execute(
                "INSERT INTO skill_versions(path, author, content) VALUES (?1, ?2, ?3)",
                params![path, author, content],
            )
            .map(drop)
            .map_err(text)
    }

    /// From the oldest to the most recent.
    pub fn skill_versions(&self, path: &str) -> Result<Vec<SkillVersion>> {
        let db = self.lock();
        let mut statement = db
            .prepare("SELECT author, content FROM skill_versions WHERE path = ?1 ORDER BY id")
            .map_err(text)?;
        let rows = statement
            .query_map([path], |r| {
                Ok(SkillVersion {
                    author: r.get(0)?,
                    content: r.get(1)?,
                })
            })
            .map_err(text)?;
        rows.collect::<rusqlite::Result<_>>().map_err(text)
    }

    /// Messages sent to the bot since the start of the conversation.
    pub fn user_turns(&self, conv: &str) -> Result<u64> {
        self.lock()
            .query_row(
                "SELECT COUNT(*) FROM messages WHERE conv = ?1 AND body LIKE '{\"role\":\"user\"%'",
                [conv],
                |r| r.get::<_, i64>(0),
            )
            .map(|n| n as u64)
            .map_err(text)
    }

    /// Reserves `conv`: two writers would mix up their messages.
    pub fn claim(&self, conv: &str) -> Result<Lock> {
        std::fs::create_dir_all(&self.locks).map_err(|e| e.to_string())?;
        // FNV-1a: the key may contain a path.
        let hash = conv.bytes().fold(0xcbf29ce484222325_u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x100000001b3)
        });
        let file =
            File::create(self.locks.join(format!("{hash:016x}"))).map_err(|e| e.to_string())?;
        file.try_lock().map_err(|_| ALREADY_OPEN.to_owned())?;
        Ok(Lock(file))
    }

    pub fn create_conversation(&self, bot: &str, folder: Option<&str>) -> Result<Conversation> {
        let db = self.lock();
        db.execute(
            "INSERT INTO conversations(bot, folder, updated) VALUES (?1, ?2, unixepoch())",
            params![bot, folder],
        )
        .map_err(text)?;
        Ok(Conversation {
            id: db.last_insert_rowid(),
            bot: bot.to_owned(),
            folder: folder.map(str::to_owned),
            title: String::new(),
            ..Conversation::default()
        })
    }

    /// The next messages leave a non-empty title as it is.
    pub fn rename(&self, id: i64, title: &str) -> Result<()> {
        self.update_conversation(
            "UPDATE conversations SET title = ?1 WHERE id = ?2",
            params![title, id],
            id,
        )
    }

    /// A turn of the bot just ended: the conversation is unread. The date is
    /// after the last reading, so that the order never depends on the clock.
    pub fn turn_ended(&self, id: i64) -> Result<()> {
        self.update_conversation(
            "UPDATE conversations
             SET turn_ended_at = MAX(?1, COALESCE(read_at, 0) + 1) WHERE id = ?2",
            params![now_ms(), id],
            id,
        )
    }

    /// The human read the conversation. Says whether it was unread.
    pub fn mark_read(&self, id: i64) -> Result<bool> {
        let db = self.lock();
        let was = db
            .query_row(
                "SELECT COALESCE(turn_ended_at, 0) > COALESCE(read_at, 0)
                 FROM conversations WHERE id = ?1",
                [id],
                |r| r.get::<_, bool>(0),
            )
            .optional()
            .map_err(text)?
            .ok_or_else(|| veloce_i18n::t!("memory.conversation_not_found", id = id))?;
        db.execute(
            "UPDATE conversations SET read_at = MAX(?1, COALESCE(turn_ended_at, 0)) WHERE id = ?2",
            params![now_ms(), id],
        )
        .map_err(text)?;
        Ok(was)
    }

    /// Level of the next turns; `None` for the bot's.
    pub fn set_reasoning(&self, id: i64, reasoning: Option<Effort>) -> Result<()> {
        self.update_conversation(
            "UPDATE conversations SET reasoning = ?1 WHERE id = ?2",
            params![reasoning.map(Effort::as_str), id],
            id,
        )
    }

    /// Plan mode of the next steps. Turning it on again erases a plan under
    /// way; setting it on when it is on changes nothing. On, it turns copilot
    /// mode off in the same step.
    pub fn set_plan(&self, id: i64, plan: bool) -> Result<()> {
        self.update_conversation(
            "UPDATE conversations
             SET plan_state = CASE WHEN ?1 AND NOT plan THEN NULL ELSE plan_state END,
                 plan = ?1,
                 copilot = copilot AND NOT ?1
             WHERE id = ?2",
            params![plan, id],
            id,
        )
    }

    /// Copilot mode of the next steps. On, it turns plan mode off in the same
    /// step and keeps the plan. The caller sees to the goal.
    pub fn set_copilot(&self, id: i64, copilot: bool) -> Result<()> {
        self.update_conversation(
            "UPDATE conversations SET copilot = ?1, plan = plan AND NOT ?1 WHERE id = ?2",
            params![copilot, id],
            id,
        )
    }

    /// Where the plan of a conversation stands, if it has one.
    pub fn plan_state(&self, id: i64) -> Result<Option<PlanState>> {
        let body: Option<Option<String>> = self
            .lock()
            .query_row(
                "SELECT plan_state FROM conversations WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .optional()
            .map_err(text)?;
        Ok(body.flatten().and_then(|s| serde_json::from_str(&s).ok()))
    }

    /// Reads, changes and writes the plan state in one step: nothing else
    /// changes it meanwhile. `change` refuses with an error, or gives the new
    /// state. Returns the state kept.
    pub fn change_plan_state(
        &self,
        id: i64,
        change: impl FnOnce(Option<PlanState>) -> Result<Option<PlanState>>,
    ) -> Result<Option<PlanState>> {
        self.change_state("plan_state", id, change)
    }

    /// Where the goal of a conversation stands, if it has one.
    pub fn goal_state(&self, id: i64) -> Result<Option<GoalState>> {
        let body: Option<Option<String>> = self
            .lock()
            .query_row(
                "SELECT goal_state FROM conversations WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .optional()
            .map_err(text)?;
        Ok(body.flatten().and_then(|s| serde_json::from_str(&s).ok()))
    }

    /// Like [`Self::change_plan_state`], for the goal.
    pub fn change_goal_state(
        &self,
        id: i64,
        change: impl FnOnce(Option<GoalState>) -> Result<Option<GoalState>>,
    ) -> Result<Option<GoalState>> {
        self.change_state("goal_state", id, change)
    }

    /// A server that starts again: no goal runs anymore. Those that were
    /// running are paused, to be resumed by the human. Returns their
    /// conversations.
    pub fn pause_running_goals(&self) -> Result<Vec<i64>> {
        let mut db = self.lock();
        let tx = db.transaction().map_err(text)?;
        let rows: Vec<(i64, String)> = {
            let mut query = tx
                .prepare(
                    "SELECT id, goal_state FROM conversations
                     WHERE json_valid(goal_state)
                       AND json_extract(goal_state, '$.phase') = 'running'",
                )
                .map_err(text)?;
            query
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(text)?
                .collect::<rusqlite::Result<_>>()
                .map_err(text)?
        };
        let mut paused = Vec::new();
        for (id, body) in rows {
            let Ok(mut goal) = serde_json::from_str::<GoalState>(&body) else {
                continue;
            };
            goal.phase = veloce_proto::GoalPhase::Paused;
            goal.reason = Some(veloce_proto::GoalReason::Restart);
            goal.waiting = false;
            let body = serde_json::to_string(&goal).map_err(|e| e.to_string())?;
            tx.execute(
                "UPDATE conversations SET goal_state = ?1 WHERE id = ?2",
                params![body, id],
            )
            .map_err(text)?;
            paused.push(id);
        }
        tx.commit().map_err(text)?;
        Ok(paused)
    }

    /// The durable tickets of a conversation, the oldest first.
    pub fn tasks(&self, conversation: i64) -> Result<Vec<TaskInfo>> {
        let db = self.lock();
        let mut statement = db
            .prepare(
                "SELECT id, conversation, caller, target, kind, state, result, is_error,
                        created, ended
                 FROM tasks WHERE conversation = ?1 ORDER BY id",
            )
            .map_err(text)?;
        let rows = statement.query_map([conversation], task).map_err(text)?;
        rows.collect::<rusqlite::Result<_>>().map_err(text)
    }

    /// One ticket, whatever its conversation; `None` if the number is unknown.
    pub fn task(&self, id: i64) -> Result<Option<TaskInfo>> {
        let db = self.lock();
        let mut statement = db
            .prepare(
                "SELECT id, conversation, caller, target, kind, state, result, is_error,
                        created, ended
                 FROM tasks WHERE id = ?1",
            )
            .map_err(text)?;
        let mut rows = statement.query_map([id], task).map_err(text)?;
        match rows.next() {
            Some(row) => row.map(Some).map_err(text),
            None => Ok(None),
        }
    }

    /// The input a ticket was given, kept in the registry to replay it.
    pub fn task_input(&self, id: i64) -> Result<Option<String>> {
        match self
            .lock()
            .query_row("SELECT input FROM tasks WHERE id = ?1", [id], |r| r.get(0))
        {
            Ok(input) => Ok(Some(input)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(text(e)),
        }
    }

    /// The largest ticket number known, 0 if none: where the numbering
    /// starts when a server opens the registry.
    pub fn max_task_id(&self) -> Result<i64> {
        self.lock()
            .query_row("SELECT COALESCE(MAX(id), 0) FROM tasks", [], |r| r.get(0))
            .map_err(text)
    }

    /// Registers a durable ticket, `running`, with the number given: the
    /// caller keeps the numbering, and never reuses a number. `target`: a
    /// [`line_key`].
    pub fn insert_task(
        &self,
        id: i64,
        conversation: i64,
        caller: &str,
        target: &str,
        kind: &str,
        input: &str,
    ) -> Result<TaskInfo> {
        let created = now_ms();
        self.lock()
            .execute(
                "INSERT INTO tasks(id, conversation, caller, target, kind, input, state, created)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'running', ?7)",
                params![
                    id,
                    conversation,
                    caller,
                    target,
                    kind,
                    truncate(input),
                    created
                ],
            )
            .map_err(text)?;
        let (target, thread) = split_line(target);
        Ok(TaskInfo {
            id,
            conversation,
            caller: caller.to_owned(),
            target: target.to_owned(),
            thread: thread.map(str::to_owned),
            kind: kind.to_owned(),
            state: TaskState::Running,
            created,
            ended: None,
            result: None,
            is_error: None,
        })
    }

    /// Changes the state of a ticket, with its result once over; `ended` is
    /// set then, and cleared if it runs again.
    pub fn set_task_state(
        &self,
        id: i64,
        state: TaskState,
        result: Option<&str>,
        is_error: Option<bool>,
    ) -> Result<()> {
        let ended = if state == TaskState::Running {
            None
        } else {
            Some(now_ms())
        };
        self.lock()
            .execute(
                "UPDATE tasks SET state = ?1, result = ?2, is_error = ?3, ended = ?4
                 WHERE id = ?5",
                params![task_state_name(state), result, is_error, ended, id],
            )
            .map(drop)
            .map_err(text)
    }

    /// Keeps the answer of a ticket until a turn has read it; nothing for a
    /// number that is not in the registry.
    pub fn keep_answer(&self, id: i64, answer: &ContentPart) -> Result<()> {
        let json = serde_json::to_string(answer).map_err(|e| e.to_string())?;
        self.lock()
            .execute(
                "UPDATE tasks SET answer = ?1 WHERE id = ?2",
                params![json, id],
            )
            .map(drop)
            .map_err(text)
    }

    /// The answer of a ticket was read by a turn: it is not to be given again.
    pub fn answer_read(&self, id: i64) -> Result<()> {
        self.lock()
            .execute("UPDATE tasks SET answer = NULL WHERE id = ?1", [id])
            .map(drop)
            .map_err(text)
    }

    /// The answers that no turn has read: ticket, conversation, answer.
    pub fn kept_answers(&self) -> Result<Vec<(i64, i64, ContentPart)>> {
        let db = self.lock();
        let mut statement = db
            .prepare(
                "SELECT id, conversation, answer FROM tasks WHERE answer IS NOT NULL ORDER BY id",
            )
            .map_err(text)?;
        let rows = statement
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, String>(2)?)))
            .map_err(text)?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(text)?;
        // One that does not read (another version wrote it) must not keep the
        // server from starting: `job` still gives its result.
        Ok(rows
            .into_iter()
            .filter_map(|(id, conversation, json)| {
                Some((id, conversation, serde_json::from_str(&json).ok()?))
            })
            .collect())
    }

    /// A server that starts again: no ticket runs anymore. Those that were
    /// running are interrupted, never replayed. Returns their numbers.
    pub fn interrupt_running_tasks(&self) -> Result<Vec<i64>> {
        let db = self.lock();
        let running: Vec<i64> = {
            let mut query = db
                .prepare("SELECT id FROM tasks WHERE state = 'running'")
                .map_err(text)?;
            query
                .query_map([], |r| r.get(0))
                .map_err(text)?
                .collect::<rusqlite::Result<_>>()
                .map_err(text)?
        };
        db.execute(
            "UPDATE tasks SET state = 'interrupted', ended = ?1 WHERE state = 'running'",
            [now_ms()],
        )
        .map_err(text)?;
        Ok(running)
    }

    /// Inserts a cron job or updates its declaration. The run state of an
    /// existing job (conversation, dedicated, last_run, next_run, last_ticket,
    /// the missed run) is preserved: only what the bot file declares is overwritten.
    pub fn upsert_cronjob(&self, job: &CronJob) -> Result<()> {
        self.lock()
            .execute(
                "INSERT INTO cronjobs(id, bot, name, schedule, prompt, conversation, enabled,
                         catch_up, on_overlap, last_run, next_run, last_ticket, dedicated,
                         title)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
                 ON CONFLICT(id) DO UPDATE SET
                     bot = excluded.bot,
                     name = excluded.name,
                     schedule = excluded.schedule,
                     prompt = excluded.prompt,
                     enabled = excluded.enabled,
                     catch_up = excluded.catch_up,
                     on_overlap = excluded.on_overlap,
                     title = excluded.title",
                params![
                    job.id,
                    job.bot,
                    job.name,
                    job.schedule,
                    job.prompt,
                    job.conversation,
                    job.enabled,
                    job.catch_up,
                    overlap_name(job.on_overlap),
                    job.last_run,
                    job.next_run,
                    job.last_ticket,
                    job.dedicated,
                    job.title
                ],
            )
            .map(drop)
            .map_err(text)
    }

    /// All cron jobs, sorted by id.
    pub fn cronjobs(&self) -> Result<Vec<CronJob>> {
        let db = self.lock();
        let mut statement = db
            .prepare(&format!(
                "SELECT {CRONJOB_COLUMNS} FROM cronjobs ORDER BY id"
            ))
            .map_err(text)?;
        let rows = statement.query_map([], cronjob).map_err(text)?;
        rows.collect::<rusqlite::Result<_>>().map_err(text)
    }

    /// One cron job; `None` if the id is unknown.
    pub fn cronjob(&self, id: &str) -> Result<Option<CronJob>> {
        self.lock()
            .query_row(
                &format!("SELECT {CRONJOB_COLUMNS} FROM cronjobs WHERE id = ?1"),
                [id],
                cronjob,
            )
            .optional()
            .map_err(text)
    }

    /// Whether a cron job runs; a disabled job keeps its run state.
    pub fn set_cronjob_enabled(&self, id: &str, enabled: bool) -> Result<()> {
        self.lock()
            .execute(
                "UPDATE cronjobs SET enabled = ?1 WHERE id = ?2",
                params![enabled, id],
            )
            .map(drop)
            .map_err(text)
    }

    /// The conversation a cron job writes in, once the bot has chosen it,
    /// and whether that conversation is dedicated to the job.
    pub fn set_cronjob_conversation(
        &self,
        id: &str,
        conversation: i64,
        dedicated: bool,
    ) -> Result<()> {
        self.lock()
            .execute(
                "UPDATE cronjobs SET conversation = ?1, dedicated = ?2 WHERE id = ?3",
                params![conversation, dedicated, id],
            )
            .map(drop)
            .map_err(text)
    }

    /// The date of the next run, alone; `None` clears it.
    pub fn set_cronjob_next_run(&self, id: &str, next_run: Option<i64>) -> Result<()> {
        self.lock()
            .execute(
                "UPDATE cronjobs SET next_run = ?1 WHERE id = ?2",
                params![next_run, id],
            )
            .map(drop)
            .map_err(text)
    }

    /// The occurrence `at` did not start; without `why`, the server was not
    /// running. Forgotten once a run starts.
    pub fn set_cronjob_missed(&self, id: &str, at: i64, why: Option<&str>) -> Result<()> {
        self.lock()
            .execute(
                "UPDATE cronjobs SET missed_run = ?1, missed_why = ?2 WHERE id = ?3",
                params![at, why, id],
            )
            .map(drop)
            .map_err(text)
    }

    /// The state of the last run and the date of the next one.
    pub fn set_cronjob_run(
        &self,
        id: &str,
        last_run: i64,
        next_run: i64,
        last_ticket: i64,
    ) -> Result<()> {
        self.lock()
            .execute(
                "UPDATE cronjobs SET last_run = ?1, next_run = ?2, last_ticket = ?3,
                     missed_run = NULL, missed_why = NULL
                 WHERE id = ?4",
                params![last_run, next_run, last_ticket, id],
            )
            .map(drop)
            .map_err(text)
    }

    /// A job removed from the bot file; its tickets stay in the registry.
    pub fn delete_cronjob(&self, id: &str) -> Result<()> {
        self.lock()
            .execute("DELETE FROM cronjobs WHERE id = ?1", [id])
            .map(drop)
            .map_err(text)
    }

    /// Keeps the `keep` most recent tickets of `kind` in the conversation and
    /// deletes the older ones, except a ticket that still runs: it is never
    /// deleted. Returns the number of tickets deleted.
    pub fn prune_tasks(&self, conversation: i64, kind: &str, keep: usize) -> Result<usize> {
        self.lock()
            .execute(
                "DELETE FROM tasks WHERE conversation = ?1 AND kind = ?2
                 AND state <> 'running' AND id NOT IN (
                     SELECT id FROM tasks WHERE conversation = ?1 AND kind = ?2
                     ORDER BY id DESC LIMIT ?3)",
                params![conversation, kind, keep as i64],
            )
            .map_err(text)
    }

    /// Keeps the `keep` last messages of the conversation and deletes the
    /// older ones, with their indexed text and their notes. Only messages a
    /// summary already covers go: what the model still reads (the messages
    /// after the summary) is never cut, so no tool result loses its call.
    /// The bots called upon keep their messages under `chat#<id>/…`: each of
    /// these keys is pruned the same way, against its own summary and its own
    /// last messages. The traces older than the newest message a key loses go
    /// with it: their turn is no longer shown. Returns the number of messages
    /// deleted, all keys together.
    pub fn prune_messages(&self, conversation: i64, keep: usize) -> Result<usize> {
        let root = chat_key(conversation);
        let keep = keep as i64;
        let mut db = self.lock();
        let tx = db.transaction().map_err(text)?;
        // Only a key that has a summary can lose messages. The `/` keeps
        // `chat#4` apart from `chat#42`.
        let keys: Vec<String> = {
            let mut query = tx
                .prepare(
                    "SELECT conv FROM summaries
                     WHERE conv = ?1 OR instr(conv, ?1 || '/') = 1",
                )
                .map_err(text)?;
            query
                .query_map([&root], |r| r.get(0))
                .map_err(text)?
                .collect::<rusqlite::Result<_>>()
                .map_err(text)?
        };
        // The messages of a key that go: covered by its summary, and older
        // than its `keep` last ones.
        const DOOMED: &str = "SELECT id FROM messages WHERE conv = ?1
             AND id <= COALESCE((SELECT upto FROM summaries WHERE conv = ?1), 0)
             AND id NOT IN (SELECT id FROM messages WHERE conv = ?1 ORDER BY id DESC LIMIT ?2)";
        let mut deleted = 0;
        for key in keys {
            // The indexed text goes first, as when a conversation is dropped.
            tx.execute(
                &format!("DELETE FROM messages_fts WHERE rowid IN ({DOOMED})"),
                params![key, keep],
            )
            .map_err(text)?;
            tx.execute(
                &format!("DELETE FROM notes WHERE conv = ?1 AND anchor IN ({DOOMED})"),
                params![key, keep],
            )
            .map_err(text)?;
            // A trace is written during its turn, the messages when it ends:
            // older than a message that goes, it is of a turn out of sight.
            tx.execute(
                &format!(
                    "DELETE FROM traces WHERE conv = ?1 AND created <
                     (SELECT MAX(created) FROM messages WHERE id IN ({DOOMED}))"
                ),
                params![key, keep],
            )
            .map_err(text)?;
            deleted += tx
                .execute(
                    &format!("DELETE FROM messages WHERE id IN ({DOOMED})"),
                    params![key, keep],
                )
                .map_err(text)?;
        }
        tx.commit().map_err(text)?;
        Ok(deleted)
    }

    fn change_state<T: serde::Serialize + serde::de::DeserializeOwned>(
        &self,
        column: &str,
        id: i64,
        change: impl FnOnce(Option<T>) -> Result<Option<T>>,
    ) -> Result<Option<T>> {
        let mut db = self.lock();
        let tx = db.transaction().map_err(text)?;
        let current: Option<Option<String>> = tx
            .query_row(
                &format!("SELECT {column} FROM conversations WHERE id = ?1"),
                [id],
                |r| r.get(0),
            )
            .optional()
            .map_err(text)?;
        let Some(current) = current else {
            return Err(veloce_i18n::t!("memory.conversation_not_found", id = id));
        };
        let current = current.and_then(|s| serde_json::from_str(&s).ok());
        let new = change(current)?;
        let body = new
            .as_ref()
            .map(serde_json::to_string)
            .transpose()
            .map_err(|e| e.to_string())?;
        tx.execute(
            &format!("UPDATE conversations SET {column} = ?1 WHERE id = ?2"),
            params![body, id],
        )
        .map_err(text)?;
        tx.commit().map_err(text)?;
        Ok(new)
    }

    fn update_conversation(
        &self,
        sql: &str,
        values: &[&dyn rusqlite::ToSql],
        id: i64,
    ) -> Result<()> {
        match self.lock().execute(sql, values).map_err(text)? {
            0 => Err(veloce_i18n::t!("memory.conversation_not_found", id = id)),
            _ => Ok(()),
        }
    }

    pub fn conversation(&self, id: i64) -> Result<Option<Conversation>> {
        self.lock()
            .query_row(&format!("{SELECT} WHERE c.id = ?1"), [id], conversation)
            .optional()
            .map_err(text)
    }

    /// The last conversation of this bot in this folder (or outside any folder).
    pub fn latest(&self, bot: &str, folder: Option<&str>) -> Result<Option<Conversation>> {
        self.lock()
            .query_row(
                &format!(
                    "{SELECT} WHERE c.bot = ?1 AND c.folder IS ?2
                     ORDER BY c.updated DESC, c.id DESC LIMIT 1"
                ),
                params![bot, folder],
                conversation,
            )
            .optional()
            .map_err(text)
    }

    /// All conversations, most recent first.
    pub fn conversations(&self) -> Result<Vec<Conversation>> {
        let db = self.lock();
        let mut statement = db
            .prepare(&format!("{SELECT} ORDER BY c.updated DESC, c.id DESC"))
            .map_err(text)?;
        let rows = statement.query_map([], conversation).map_err(text)?;
        rows.collect::<rusqlite::Result<_>>().map_err(text)
    }

    /// The providers that conversations chose over that of their bot. Reads no
    /// message: [`Self::conversations`] costs far more.
    pub fn chosen_providers(&self) -> Result<Vec<String>> {
        let db = self.lock();
        let mut statement = db
            .prepare("SELECT DISTINCT provider FROM conversations WHERE provider IS NOT NULL")
            .map_err(text)?;
        let rows = statement.query_map([], |r| r.get(0)).map_err(text)?;
        rows.collect::<rusqlite::Result<_>>().map_err(text)
    }

    /// Archives a message and returns its id.
    pub fn append(&self, conv: &str, message: &Message) -> Result<i64> {
        let mut db = self.lock();
        let tx = db.transaction().map_err(text)?;
        let body = serde_json::to_string(message).map_err(|e| e.to_string())?;
        tx.execute(
            "INSERT INTO messages(conv, body) VALUES (?1, ?2)",
            params![conv, body],
        )
        .map_err(text)?;
        let id = tx.last_insert_rowid();
        tx.execute(
            "INSERT INTO messages_fts(rowid, text) VALUES (?1, ?2)",
            params![id, searchable(message)],
        )
        .map_err(text)?;
        // Date and title of the conversation, if it is a conversation.
        if let Some(number) = conv.strip_prefix(CHAT) {
            let title: String = match message.role {
                // One line: the words of two lines stay apart.
                // The first part is what was typed, the next ones are files.
                Role::User => message
                    .content
                    .first()
                    .and_then(|p| match p {
                        ContentPart::Text { text } if !text.starts_with("Attached file: /") => {
                            Some(text.as_str())
                        }
                        _ => None,
                    })
                    .unwrap_or_default()
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(60)
                    .collect(),
                _ => String::new(),
            };
            tx.execute(
                "UPDATE conversations SET updated = unixepoch(),
                 title = CASE title WHEN '' THEN ?2 ELSE title END WHERE id = ?1",
                params![number, title],
            )
            .map_err(text)?;
        }
        tx.commit().map_err(text)?;
        Ok(id)
    }

    /// Keeps what a consulted bot did for a call. A call whose events go on
    /// after the turn has one row more: [`Self::traces`] joins them.
    pub fn add_trace(&self, conv: &str, trace: &Trace) -> Result<()> {
        let body = serde_json::to_string(trace).map_err(|e| e.to_string())?;
        self.lock()
            .execute(
                "INSERT INTO traces(conv, call_id, body) VALUES (?1, ?2, ?3)",
                params![conv, trace.call_id, body],
            )
            .map(drop)
            .map_err(text)
    }

    /// The traces of a conversation, one per call, in the order they began.
    pub fn traces(&self, conv: &str) -> Result<Vec<Trace>> {
        let db = self.lock();
        let mut query = db
            .prepare("SELECT body FROM traces WHERE conv = ?1 ORDER BY id")
            .map_err(text)?;
        let rows = query
            .query_map([conv], |r| r.get::<_, String>(0))
            .map_err(text)?;
        let mut all: Vec<Trace> = Vec::new();
        for row in rows {
            let body = row.map_err(text)?;
            // A row that cannot be read is left out: the rest still shows.
            let Ok(trace) = serde_json::from_str::<Trace>(&body) else {
                continue;
            };
            match all.iter_mut().find(|t| t.call_id == trace.call_id) {
                Some(old) => {
                    // A row written after the turn does not know when it began.
                    old.started_ms = match (old.started_ms, trace.started_ms) {
                        (0, known) | (known, 0) => known,
                        (a, b) => a.min(b),
                    };
                    old.ended_ms = old.ended_ms.max(trace.ended_ms);
                    old.events.extend(trace.events);
                }
                None => all.push(trace),
            }
        }
        Ok(all)
    }

    /// Id of the last message of the conversation, 0 without any.
    pub fn last_id(&self, conv: &str) -> Result<i64> {
        self.lock()
            .query_row(
                "SELECT COALESCE(MAX(id), 0) FROM messages WHERE conv = ?1 AND active",
                [conv],
                |r| r.get(0),
            )
            .map_err(text)
    }

    /// Keeps what a turn showed besides its messages (`Event::MessageEnd`,
    /// `Event::Learned`), tied to the id of the last message of the turn.
    pub fn add_notes(&self, conv: &str, anchor: i64, events: &[Event]) -> Result<()> {
        let bodies = events
            .iter()
            .map(|e| serde_json::to_string(e).map_err(|e| e.to_string()))
            .collect::<Result<Vec<_>>>()?;
        let db = self.lock();
        let tx = db.unchecked_transaction().map_err(text)?;
        for body in bodies {
            tx.execute(
                "INSERT INTO notes(conv, anchor, body) VALUES (?1, ?2, ?3)",
                params![conv, anchor, body],
            )
            .map_err(text)?;
        }
        tx.commit().map_err(text)
    }

    /// The notes of a conversation as `(anchor, event)`, in the order they were kept.
    pub fn notes(&self, conv: &str) -> Result<Vec<(i64, Event)>> {
        let db = self.lock();
        let mut query = db
            .prepare("SELECT anchor, body FROM notes WHERE conv = ?1 ORDER BY id")
            .map_err(text)?;
        let rows = query
            .query_map([conv], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
            })
            .map_err(text)?;
        let mut all = Vec::new();
        for row in rows {
            let (anchor, body) = row.map_err(text)?;
            // A row that cannot be read is left out: the rest still shows.
            if let Ok(event) = serde_json::from_str::<Event>(&body) {
                all.push((anchor, event));
            }
        }
        Ok(all)
    }

    /// Current summary and the messages it does not cover.
    pub fn load(&self, conv: &str) -> Result<Saved> {
        let db = self.lock();
        let summary: Option<(String, i64)> = db
            .query_row(
                "SELECT text, upto FROM summaries WHERE conv = ?1",
                [conv],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(text)?;
        let after = summary.as_ref().map_or(0, |s| s.1);
        let mut query = db
            .prepare(
                "SELECT id, body FROM messages WHERE conv = ?1 AND active AND id > ?2 ORDER BY id",
            )
            .map_err(text)?;
        let rows = query
            .query_map(params![conv, after], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
            })
            .map_err(text)?;
        let mut messages = Vec::new();
        for row in rows {
            let (id, body) = row.map_err(text)?;
            messages.push((id, serde_json::from_str(&body).map_err(|e| e.to_string())?));
        }
        Ok((summary.map(|s| s.0), messages))
    }

    /// Replaces the summary; it covers messages up to `upto` included.
    /// The notes of the messages it covers are no longer shown: they go.
    pub fn summarize(&self, conv: &str, summary: &str, upto: i64) -> Result<()> {
        let db = self.lock();
        let tx = db.unchecked_transaction().map_err(text)?;
        tx.execute(
            "INSERT INTO summaries(conv, text, upto) VALUES (?1, ?2, ?3)
             ON CONFLICT(conv) DO UPDATE SET text = ?2, upto = ?3",
            params![conv, summary, upto],
        )
        .map_err(text)?;
        tx.execute(
            "DELETE FROM notes WHERE conv = ?1 AND anchor <= ?2",
            params![conv, upto],
        )
        .map_err(text)?;
        tx.commit().map_err(text)
    }

    /// Full text of a message of this conversation.
    pub fn recall(&self, conv: &str, id: i64) -> Result<Option<String>> {
        self.lock()
            .query_row(
                "SELECT f.text FROM messages m JOIN messages_fts f ON f.rowid = m.id
                 WHERE m.conv = ?1 AND m.id = ?2",
                params![conv, id],
                |r| r.get(0),
            )
            .optional()
            .map_err(text)
    }

    /// (id, role, excerpt) of the most relevant messages.
    pub fn search_archive(
        &self,
        conv: &str,
        query: &str,
        k: usize,
    ) -> Result<Vec<(i64, &'static str, String)>> {
        let query = fts_query(query);
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let db = self.lock();
        let mut statement = db
            .prepare(
                "SELECT m.id, m.body, snippet(messages_fts, 0, '', '', '…', 24)
                 FROM messages_fts JOIN messages m ON m.id = messages_fts.rowid
                 WHERE messages_fts MATCH ?1 AND m.conv = ?2 ORDER BY rank LIMIT ?3",
            )
            .map_err(text)?;
        let rows = statement
            .query_map(params![query, conv, k as i64], |r| {
                Ok((r.get(0)?, r.get::<_, String>(1)?, r.get(2)?))
            })
            .map_err(text)?;
        rows.map(|row| {
            let (id, body, excerpt) = row.map_err(text)?;
            let role = serde_json::from_str::<Message>(&body).map_or("?", |m| role_name(m.role));
            Ok((id, role, excerpt))
        })
        .collect()
    }
}

impl MemoryStore for Store {
    fn put(&self, scope: &str, content: &str, pinned: bool) -> Result<i64> {
        let mut db = self.lock();
        let tx = db.transaction().map_err(text)?;
        tx.execute(
            "INSERT INTO memories(scope, text, pinned) VALUES (?1, ?2, ?3)",
            params![scope, content, pinned],
        )
        .map_err(text)?;
        let id = tx.last_insert_rowid();
        tx.execute(
            "INSERT INTO memories_fts(rowid, text) VALUES (?1, ?2)",
            params![id, content],
        )
        .map_err(text)?;
        tx.commit().map_err(text)?;
        Ok(id)
    }

    fn search(&self, query: &str, scopes: &[String], k: usize) -> Result<Vec<Memory>> {
        let query = fts_query(query);
        if query.is_empty() || scopes.is_empty() {
            return Ok(Vec::new());
        }
        let db = self.lock();
        let sql = format!(
            "SELECT m.id, m.scope, m.text, m.pinned
             FROM memories_fts JOIN memories m ON m.id = memories_fts.rowid
             WHERE memories_fts MATCH ? AND m.scope IN ({}) ORDER BY rank LIMIT {k}",
            marks(scopes.len())
        );
        let mut statement = db.prepare(&sql).map_err(text)?;
        let rows = statement
            .query_map(
                params_from_iter(std::iter::once(&query).chain(scopes)),
                memory,
            )
            .map_err(text)?;
        rows.collect::<rusqlite::Result<_>>().map_err(text)
    }

    fn get(&self, id: i64) -> Result<Option<Memory>> {
        self.lock()
            .query_row(
                "SELECT id, scope, text, pinned FROM memories WHERE id = ?1",
                [id],
                memory,
            )
            .optional()
            .map_err(text)
    }

    fn forget(&self, id: i64, scopes: &[String]) -> Result<bool> {
        if !self.get(id)?.is_some_and(|m| scopes.contains(&m.scope)) {
            return Ok(false);
        }
        // Both or none: an index entry left alone would refuse the next memory,
        // which takes the same number, and every one after it.
        let mut db = self.lock();
        let tx = db.transaction().map_err(text)?;
        tx.execute("DELETE FROM memories WHERE id = ?1", [id])
            .map_err(text)?;
        tx.execute("DELETE FROM memories_fts WHERE rowid = ?1", [id])
            .map_err(text)?;
        tx.commit().map_err(text)?;
        Ok(true)
    }

    fn list(&self, scopes: &[String]) -> Result<Vec<Memory>> {
        if scopes.is_empty() {
            return Ok(Vec::new());
        }
        let db = self.lock();
        let sql = format!(
            "SELECT id, scope, text, pinned FROM memories WHERE scope IN ({}) ORDER BY id DESC",
            marks(scopes.len())
        );
        let mut statement = db.prepare(&sql).map_err(text)?;
        let rows = statement
            .query_map(params_from_iter(scopes), memory)
            .map_err(text)?;
        rows.collect::<rusqlite::Result<_>>().map_err(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The list is read at every opening of an interface, under the lock that
    /// every other request waits for. Its cost must follow the length of a turn,
    /// not its square: a turn of a few hundred messages once took a second.
    #[test]
    fn a_long_turn_does_not_slow_the_list_down() {
        let dir = std::env::temp_dir().join(format!("veloce-list-{}", std::process::id()));
        let store = Store::open(&dir.join("veloce.db")).unwrap();
        let id = store.create_conversation("a", None).unwrap().id;
        let add = |body: &str| {
            let conv = chat_key(id);
            store
                .lock()
                .execute(
                    "INSERT INTO messages(conv, body) VALUES (?1, ?2)",
                    params![conv, body],
                )
                .unwrap();
        };
        let steps = || {
            let db = store.lock();
            let mut list = db.prepare(SELECT).unwrap();
            let rows = list.query_map([], conversation).unwrap();
            assert_eq!(rows.count(), 1);
            list.get_status(rusqlite::StatementStatus::VmStep)
        };
        let step = r#"{"role":"assistant","content":[{"type":"tool_call","id":"1","name":"read","arguments":{}}]}"#;
        add(r#"{"role":"user","content":[{"type":"text","text":"go"}]}"#);
        (0..100).for_each(|_| add(step));
        let short = steps();
        (0..900).for_each(|_| add(step));
        let long = steps();
        assert!(long < short * 20, "{short} steps, then {long}");

        // A question is still found at the end of such a turn, until it is answered.
        assert!(!store.conversations().unwrap()[0].awaiting_answer);
        add(
            r#"{"role":"assistant","content":[{"type":"tool_call","id":"q","name":"ask_user","arguments":{}}]}"#,
        );
        add(
            r#"{"role":"tool","content":[{"type":"tool_result","call_id":"q","content":"","is_error":false}]}"#,
        );
        assert!(store.conversations().unwrap()[0].awaiting_answer);
        add(r#"{"role":"user","content":[{"type":"text","text":"yes"}]}"#);
        assert!(!store.conversations().unwrap()[0].awaiting_answer);
        drop(store);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
