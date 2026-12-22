//! `veloce usage`: tokens and dollars spent.

use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Result;
use serde_json::{Map, Value, json};
use veloce_i18n::t;
use veloce_memory::{UsageFilter, UsageGroup, UsageKey, UsageRow, UsageTotal, summarize};

#[derive(clap::Args)]
pub struct Args {
    /// Period: a number of hours (h), days (d) or weeks (w).
    #[arg(long, default_value = "30d", value_parser = parse_period)]
    since: i64,
    /// Only this bot.
    #[arg(long)]
    bot: Option<String>,
    /// Only this room.
    #[arg(long)]
    room: Option<String>,
    /// Only this conversation.
    #[arg(long)]
    conv: Option<i64>,
    /// Only this caller: the bot that asked, for a delegated turn.
    #[arg(long)]
    caller: Option<String>,
    /// Groups by bot, model, provider, room, conv, caller or day; bot and model by default.
    #[arg(long, value_parser = parse_key)]
    by: Option<UsageKey>,
    /// Machine-readable output.
    #[arg(long)]
    json: bool,
}

/// Seconds.
pub(crate) fn parse_period(text: &str) -> Result<i64, String> {
    let unit = match text.chars().last() {
        Some('h') => 3600,
        Some('d') => 86_400,
        Some('w') => 7 * 86_400,
        _ => return Err(t!("app.usage.bad_period")),
    };
    text[..text.len() - 1]
        .parse::<u32>()
        .map(|n| i64::from(n) * unit)
        .map_err(|_| t!("app.usage.bad_period"))
}

pub(crate) fn parse_key(name: &str) -> Result<UsageKey, String> {
    match name {
        "bot" => Ok(UsageKey::Bot),
        "model" => Ok(UsageKey::Model),
        "provider" => Ok(UsageKey::Provider),
        "room" => Ok(UsageKey::Room),
        "conv" => Ok(UsageKey::Conversation),
        "caller" => Ok(UsageKey::Caller),
        "day" => Ok(UsageKey::Day),
        _ => Err(t!("app.usage.bad_key")),
    }
}

/// Name in the JSON output, and column title.
fn names(key: UsageKey) -> (&'static str, String) {
    match key {
        UsageKey::Bot => ("bot", t!("app.usage.bot")),
        UsageKey::Model => ("model", t!("app.usage.model")),
        UsageKey::Provider => ("provider", t!("app.usage.provider")),
        UsageKey::Room => ("room", t!("app.usage.room")),
        UsageKey::Conversation => ("conv", t!("app.usage.conv")),
        UsageKey::Caller => ("caller", t!("app.usage.caller")),
        UsageKey::Day => ("day", t!("app.usage.day")),
    }
}

fn dollars(microusd: i64) -> f64 {
    microusd as f64 / 1e6
}

fn entry(total: &UsageTotal) -> Map<String, Value> {
    // Null rather than 0 when no call has a price.
    let cost =
        (total.unpriced < total.calls || total.calls == 0).then(|| dollars(total.cost_microusd));
    let value = json!({
        "calls": total.calls,
        "input": total.input,
        "output": total.output,
        "cache_read": total.cache_read,
        "cache_write": total.cache_write,
        "cost_usd": cost,
        "unpriced_calls": total.unpriced,
        "partial": total.unpriced > 0,
    });
    match value {
        Value::Object(map) => map,
        _ => Map::new(),
    }
}

/// `$1.2345`; `≥ $1.2345` if some calls have no price, `?` if none has one.
fn cost(total: &UsageTotal) -> String {
    let known = format!("${:.4}", dollars(total.cost_microusd));
    match total.unpriced {
        0 => known,
        n if n == total.calls => "?".into(),
        _ => format!("≥ {known}"),
    }
}

fn cells(total: &UsageTotal) -> [String; 6] {
    [
        total.calls.to_string(),
        total.input.to_string(),
        total.output.to_string(),
        total.cache_read.to_string(),
        total.cache_write.to_string(),
        cost(total),
    ]
}

/// Totals of a selection of calls.
pub(crate) struct Report {
    since: i64,
    keys: Vec<UsageKey>,
    groups: Vec<UsageGroup>,
    total: UsageTotal,
}

/// `filter.since` is here a period in seconds, counted back from now.
pub(crate) fn report(
    rows: &[UsageRow],
    mut filter: UsageFilter,
    by: Option<UsageKey>,
) -> Result<Report> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() as i64;
    filter.since = now.saturating_sub(filter.since);
    let keys = match by {
        Some(key) => vec![key],
        None => vec![UsageKey::Bot, UsageKey::Model],
    };
    let (groups, total) = summarize(rows, &filter, &keys);
    Ok(Report {
        since: filter.since,
        keys,
        groups,
        total,
    })
}

impl Report {
    /// Output of `--json` and of `usage.summary`.
    pub(crate) fn json(&self) -> Value {
        let groups: Vec<Value> = self
            .groups
            .iter()
            .map(|(values, total)| {
                let mut entry = entry(total);
                for (key, value) in self.keys.iter().zip(values) {
                    entry.insert(names(*key).0.into(), json!(value));
                }
                Value::Object(entry)
            })
            .collect();
        json!({"since": self.since, "groups": groups, "total": entry(&self.total)})
    }
}

pub fn run(args: Args) -> Result<()> {
    let store = crate::team(None)?.open_store()?;
    let filter = UsageFilter {
        since: args.since,
        bot: args.bot,
        room: args.room,
        conversation: args.conv,
        caller: args.caller,
    };
    let rows = store.usage().map_err(anyhow::Error::msg)?;
    let report = report(&rows, filter, args.by)?;

    if args.json {
        println!("{}", report.json());
        return Ok(());
    }
    let Report {
        keys,
        groups,
        total,
        ..
    } = report;
    if groups.is_empty() {
        println!("{}", t!("app.usage.none"));
        return Ok(());
    }

    let mut table: Vec<Vec<String>> = vec![
        keys.iter()
            .map(|k| names(*k).1)
            .chain([
                t!("app.usage.calls"),
                t!("app.usage.input"),
                t!("app.usage.output"),
                t!("app.usage.cache_read"),
                t!("app.usage.cache_write"),
                t!("app.usage.cost"),
            ])
            .collect(),
    ];
    for (values, total) in &groups {
        let values = values
            .iter()
            .map(|v| v.as_deref().map_or_else(|| "-".into(), crate::clean));
        table.push(values.chain(cells(total)).collect());
    }
    let mut last = vec![String::new(); keys.len()];
    last[0] = t!("app.usage.total");
    last.extend(cells(&total));
    table.push(last);

    let widths: Vec<usize> = (0..table[0].len())
        .map(|i| {
            table
                .iter()
                .map(|r| r[i].chars().count())
                .max()
                .unwrap_or(0)
        })
        .collect();
    for row in table {
        let line: Vec<String> = row
            .iter()
            .zip(&widths)
            .enumerate()
            // Names to the left, figures to the right.
            .map(|(i, (cell, &width))| match i < keys.len() {
                true => format!("{cell:<width$}"),
                false => format!("{cell:>width$}"),
            })
            .collect();
        println!("{}", line.join("  ").trim_end());
    }
    if total.unpriced > 0 {
        println!("{}", t!("app.usage.partial", calls = total.unpriced));
    }
    Ok(())
}
