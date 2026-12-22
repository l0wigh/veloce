//! Tokens consumed, one row per model call.

use rusqlite::{Connection, OptionalExtension, params};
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

/// What was spent since the server's local midnight, by every conversation
/// and process using this database.
#[derive(Debug, Clone, PartialEq)]
pub struct Today {
    /// `YYYY-MM-DD`, in the time zone of the server.
    pub date: String,
    /// Offset of that zone now, such as `UTC+01:00`.
    pub zone: String,
    /// Sum of the calls that have a price.
    pub spent_microusd: u64,
}

/// The sum made so far, to only add the newer rows next time.
#[derive(Default)]
pub(crate) struct Sum {
    since: i64,
    /// Last row counted, and what it was: ids come back once rows are erased.
    last: i64,
    mark: Option<String>,
    microusd: i64,
}

fn zone(seconds: i64) -> String {
    let sign = if seconds < 0 { '-' } else { '+' };
    let minutes = seconds.unsigned_abs() / 60;
    format!("UTC{sign}{:02}:{:02}", minutes / 60, minutes % 60)
}

impl Store {
    pub fn today(&self) -> Result<Today> {
        let now = self
            .lock()
            .query_row("SELECT unixepoch()", [], |r| r.get(0))
            .map_err(text)?;
        self.day_of(now)
    }

    /// The local day holding `now`, and what was spent from its start.
    fn day_of(&self, now: i64) -> Result<Today> {
        let db = self.lock();
        let (since, date, offset): (i64, String, i64) = db
            .prepare_cached(
                "SELECT unixepoch(?1, 'unixepoch', 'localtime', 'start of day', 'utc'),
                        date(?1, 'unixepoch', 'localtime'),
                        unixepoch(?1, 'unixepoch', 'localtime') - ?1",
            )
            .and_then(|mut s| s.query_row([now], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))))
            .map_err(text)?;
        let mark = |id: i64| -> Result<Option<String>> {
            db.prepare_cached("SELECT created || ' ' || turn FROM usage WHERE id = ?1")
                .and_then(|mut s| s.query_row([id], |r| r.get(0)).optional())
                .map_err(text)
        };
        let mut sum = self.spent.lock().unwrap_or_else(|e| e.into_inner());
        if sum.since != since || mark(sum.last)? != sum.mark {
            *sum = Sum {
                since,
                ..Sum::default()
            };
        }
        // Only the rows after the last one counted are read, by their id.
        let (added, last): (i64, i64) = db
            .prepare_cached(
                "SELECT (SELECT COALESCE(SUM(cost_microusd), 0) FROM usage
                         WHERE id > ?1 AND created >= ?2),
                        (SELECT COALESCE(MAX(id), 0) FROM usage)",
            )
            .and_then(|mut s| s.query_row([sum.last, since], |r| Ok((r.get(0)?, r.get(1)?))))
            .map_err(text)?;
        sum.microusd = sum.microusd.saturating_add(added);
        sum.last = last;
        sum.mark = mark(last)?;
        Ok(Today {
            date,
            zone: zone(offset),
            spent_microusd: u64::try_from(sum.microusd).unwrap_or(0),
        })
    }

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

    /// What a room has spent, all its calls with a price together.
    pub fn spent_in_room(&self, room: &str) -> Result<u64> {
        let spent: i64 = self
            .lock()
            .query_row(
                "SELECT COALESCE(SUM(cost_microusd), 0) FROM usage WHERE room = ?1",
                [room],
                |r| r.get(0),
            )
            .map_err(text)?;
        Ok(u64::try_from(spent).unwrap_or(0))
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
    /// Bot that asked, for a delegated turn.
    pub caller: Option<String>,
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
            && self
                .caller
                .as_ref()
                .is_none_or(|c| row.caller.as_ref() == Some(c))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UsageKey {
    Bot,
    Model,
    Provider,
    Room,
    Conversation,
    /// Bot that asked, for a delegated turn.
    Caller,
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
            Self::Caller => row.caller.clone(),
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
    fn the_day_adds_up_new_rows_and_starts_over() {
        let path = std::env::temp_dir().join(format!("veloce-today-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        let store = Store::open(&path.join("veloce.db")).unwrap();
        let other = Store::open(&path.join("veloce.db")).unwrap();
        // 2026-12-17, noon UTC.
        let now = 1_797_508_800;
        let row = |created, cost| UsageRow {
            created,
            turn: format!("{created}"),
            cost_microusd: cost,
            ..UsageRow::default()
        };
        store
            .record_usage(&row(now - 3 * 86_400, Some(100)))
            .unwrap();
        store.record_usage(&row(now, Some(5))).unwrap();
        store.record_usage(&row(now, None)).unwrap();
        assert_eq!(store.day_of(now).unwrap().spent_microusd, 5);
        // Written by another process.
        other.record_usage(&row(now + 1, Some(7))).unwrap();
        assert_eq!(store.day_of(now).unwrap().spent_microusd, 12);
        assert_eq!(store.day_of(now).unwrap().spent_microusd, 12);
        assert_eq!(store.day_of(now + 3 * 86_400).unwrap().spent_microusd, 0);
        // Erased, the ids are given again.
        store.day_of(now).unwrap();
        other.wipe().unwrap();
        for _ in 0..4 {
            other.record_usage(&row(now + 2, Some(1))).unwrap();
        }
        assert_eq!(store.day_of(now).unwrap().spent_microusd, 4);
        assert_eq!(
            (zone(3_600), zone(-12_600)),
            ("UTC+01:00".into(), "UTC-03:30".into())
        );
        std::fs::remove_dir_all(&path).unwrap();
    }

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

    #[test]
    fn caller_filters_and_groups() {
        let row = |caller: Option<&str>, cost| UsageRow {
            caller: caller.map(str::to_owned),
            cost_microusd: cost,
            ..UsageRow::default()
        };
        let rows = [
            row(Some("a"), Some(5)),
            row(None, Some(7)),
            row(Some("a"), Some(3)),
        ];
        let filter = UsageFilter {
            caller: Some("a".to_owned()),
            ..UsageFilter::default()
        };
        let (groups, total) = summarize(&rows, &filter, &[UsageKey::Caller]);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].0, [Some("a".to_owned())]);
        assert_eq!((groups[0].1.calls, groups[0].1.cost_microusd), (2, 8));
        assert_eq!((total.calls, total.cost_microusd), (2, 8));
        // Rows outside any delegation group under a null key.
        let (groups, total) = summarize(&rows, &UsageFilter::default(), &[UsageKey::Caller]);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].0, [None]);
        assert_eq!(groups[1].0, [Some("a".to_owned())]);
        assert_eq!(total.calls, 3);
    }

    #[test]
    fn a_room_total_adds_up_its_priced_calls() {
        let path = std::env::temp_dir().join(format!("veloce-room-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        let store = Store::open(&path.join("veloce.db")).unwrap();
        let row = |room: Option<&str>, cost| UsageRow {
            room: room.map(str::to_owned),
            cost_microusd: cost,
            ..UsageRow::default()
        };
        store.record_usage(&row(Some("r"), Some(5))).unwrap();
        store.record_usage(&row(Some("r"), None)).unwrap();
        store.record_usage(&row(Some("r"), Some(7))).unwrap();
        store.record_usage(&row(Some("other"), Some(100))).unwrap();
        store.record_usage(&row(None, Some(100))).unwrap();
        assert_eq!(store.spent_in_room("r").unwrap(), 12);
        assert_eq!(store.spent_in_room("other").unwrap(), 100);
        assert_eq!(store.spent_in_room("nobody").unwrap(), 0);
        std::fs::remove_dir_all(&path).unwrap();
    }
}
