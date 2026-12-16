//! Tokens consumed, one row per model call.

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use veloce_proto::Usage;

use crate::Result;
use crate::sqlite::{Store, text};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UsageRow {
    /// Date of the call; set by the database on recording.
    pub created: i64,
    /// Undo point of the turn, shared with the bots called on.
    pub turn: String,
    pub bot: String,
    pub provider: String,
    pub model: String,
    /// `reply`, `compact`, `judge` or `reflect`.
    pub purpose: String,
    /// None outside a conversation, or once it is deleted.
    pub conversation: Option<i64>,
    pub room: Option<String>,
    /// Bot that asked, for a delegated turn.
    pub caller: Option<String>,
    /// Includes the tokens read from and written to cache.
    pub input: i64,
    pub output: i64,
    pub cache_read: i64,
    pub cache_write: i64,
    /// Millionths of a dollar; None if the price is unknown.
    pub cost_microusd: Option<i64>,
}

impl UsageRow {
    pub fn count(&mut self, usage: Usage) {
        let count = |n: u64| i64::try_from(n).unwrap_or(i64::MAX);
        self.input = count(usage.input_tokens);
        self.output = count(usage.output_tokens);
        self.cache_read = count(usage.cache_read_tokens);
        self.cache_write = count(usage.cache_write_tokens);
    }
}

pub(crate) const COLUMNS: &str = "created, turn, bot, provider, model, purpose, conversation, \
room, caller, input, output, cache_read, cache_write, cost_microusd";

/// Inserts a row with its date.
pub(crate) fn insert(db: &Connection, row: &UsageRow) -> rusqlite::Result<()> {
    db.prepare_cached(&format!(
        "INSERT INTO usage({COLUMNS})
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)"
    ))?
    .execute(params![
        row.created,
        row.turn,
        row.bot,
        row.provider,
        row.model,
        row.purpose,
        row.conversation,
        row.room,
        row.caller,
        row.input,
        row.output,
        row.cache_read,
        row.cache_write,
        row.cost_microusd,
    ])
    .map(drop)
}

pub(crate) fn rows(db: &Connection) -> Result<Vec<UsageRow>> {
    let mut statement = db
        .prepare(&format!("SELECT {COLUMNS} FROM usage ORDER BY id"))
        .map_err(text)?;
    let rows = statement
        .query_map([], |r| {
            Ok(UsageRow {
                created: r.get(0)?,
                turn: r.get(1)?,
                bot: r.get(2)?,
                provider: r.get(3)?,
                model: r.get(4)?,
                purpose: r.get(5)?,
                conversation: r.get(6)?,
                room: r.get(7)?,
                caller: r.get(8)?,
                input: r.get(9)?,
                output: r.get(10)?,
                cache_read: r.get(11)?,
                cache_write: r.get(12)?,
                cost_microusd: r.get(13)?,
            })
        })
        .map_err(text)?;
    rows.collect::<rusqlite::Result<_>>().map_err(text)
}

impl Store {
    /// Records a call, dated now.
    pub fn record_usage(&self, row: &UsageRow) -> Result<()> {
        let db = self.lock();
        let now = db
            .query_row("SELECT unixepoch()", [], |r| r.get(0))
            .map_err(text)?;
        let row = UsageRow {
            created: now,
            ..row.clone()
        };
        insert(&db, &row).map_err(text)
    }

    /// From the oldest to the most recent.
    pub fn usage(&self) -> Result<Vec<UsageRow>> {
        rows(&self.lock())
    }
}
