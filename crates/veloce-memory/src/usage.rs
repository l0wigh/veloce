//! Tokens consumed, one row per model call.

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use veloce_proto::Usage;

use crate::Result;
use crate::sqlite::{Store, text};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UsageRow {
    /// Date of the call; 0 to have the database set it on recording.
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
    /// Records a call, dated now unless it has a date.
    pub fn record_usage(&self, row: &UsageRow) -> Result<()> {
        let db = self.lock();
        let mut row = row.clone();
        if row.created == 0 {
            row.created = db
                .query_row("SELECT unixepoch()", [], |r| r.get(0))
                .map_err(text)?;
        }
        insert(&db, &row).map_err(text)
    }

    /// From the oldest to the most recent.
    pub fn usage(&self) -> Result<Vec<UsageRow>> {
        rows(&self.lock())
    }
}

/// Which calls to add up; None keeps them all.
#[derive(Debug, Default)]
pub struct UsageFilter {
    /// Unix seconds.
    pub since: i64,
    pub bot: Option<String>,
    pub room: Option<String>,
    pub conversation: Option<i64>,
}

impl UsageFilter {
    fn keeps(&self, row: &UsageRow) -> bool {
        row.created >= self.since
            && self.bot.as_ref().is_none_or(|b| *b == row.bot)
            && self
                .room
                .as_ref()
                .is_none_or(|r| row.room.as_ref() == Some(r))
            && self
                .conversation
                .is_none_or(|c| row.conversation == Some(c))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UsageKey {
    Bot,
    Model,
    Provider,
    Room,
    Conversation,
    /// In UTC.
    Day,
}

impl UsageKey {
    /// None for a row outside any room or conversation.
    fn of(self, row: &UsageRow) -> Option<String> {
        match self {
            Self::Bot => Some(row.bot.clone()),
            Self::Model => Some(row.model.clone()),
            Self::Provider => Some(row.provider.clone()),
            Self::Room => row.room.clone(),
            Self::Conversation => row.conversation.map(|c| c.to_string()),
            Self::Day => Some(date(row.created)),
        }
    }
}

/// `YYYY-MM-DD` in UTC.
fn date(at: i64) -> String {
    // Howard Hinnant's `civil_from_days`, with years starting in March.
    let days = at.div_euclid(86_400) + 719_468;
    let era = days.div_euclid(146_097);
    let day = days.rem_euclid(146_097);
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let day_of_year = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    let year = year + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct UsageTotal {
    pub calls: u64,
    pub input: i64,
    pub output: i64,
    pub cache_read: i64,
    pub cache_write: i64,
    /// Sum of the calls that have a price.
    pub cost_microusd: i64,
    /// Calls left out of that sum.
    pub unpriced: u64,
}

impl UsageTotal {
    fn add(&mut self, row: &UsageRow) {
        self.calls += 1;
        self.input = self.input.saturating_add(row.input);
        self.output = self.output.saturating_add(row.output);
        self.cache_read = self.cache_read.saturating_add(row.cache_read);
        self.cache_write = self.cache_write.saturating_add(row.cache_write);
        match row.cost_microusd {
            Some(cost) => self.cost_microusd = self.cost_microusd.saturating_add(cost),
            None => self.unpriced += 1,
        }
    }
}

/// The values of the keys, and what they add up to.
pub type UsageGroup = (Vec<Option<String>>, UsageTotal);

/// Totals by the values of `keys`, sorted by them, and the overall one.
pub fn summarize(
    rows: &[UsageRow],
    filter: &UsageFilter,
    keys: &[UsageKey],
) -> (Vec<UsageGroup>, UsageTotal) {
    let mut groups = std::collections::BTreeMap::<Vec<Option<String>>, UsageTotal>::new();
    let mut total = UsageTotal::default();
    for row in rows.iter().filter(|r| filter.keeps(r)) {
        let key = keys.iter().map(|k| k.of(row)).collect();
        groups.entry(key).or_default().add(row);
        total.add(row);
    }
    (groups.into_iter().collect(), total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_written_in_utc() {
        assert_eq!(date(0), "1970-01-01");
        assert_eq!(date(1_797_379_199), "2026-12-15");
        assert_eq!(date(1_797_379_200), "2026-12-16");
        assert_eq!(date(951_782_400), "2000-02-29");
    }

    #[test]
    fn a_total_tells_what_it_leaves_out() {
        let row = |bot: &str, cost| UsageRow {
            created: 100,
            bot: bot.into(),
            input: 10,
            cost_microusd: cost,
            ..UsageRow::default()
        };
        let rows = [row("a", Some(5)), row("a", None), row("b", Some(7))];
        let (groups, total) = summarize(&rows, &UsageFilter::default(), &[UsageKey::Bot]);
        assert_eq!(groups[0].0, [Some("a".to_owned())]);
        assert_eq!((groups[0].1.cost_microusd, groups[0].1.unpriced), (5, 1));
        assert_eq!(
            (total.calls, total.cost_microusd, total.unpriced),
            (3, 12, 1)
        );
        let later = UsageFilter {
            since: 101,
            ..UsageFilter::default()
        };
        assert_eq!(summarize(&rows, &later, &[]).1, UsageTotal::default());
    }
}
