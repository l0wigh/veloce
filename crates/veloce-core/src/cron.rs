//! Cron jobs: the `[[cron]]` tables of a bot file, asking the bot something at
//! each occurrence of a schedule. The jobs are synced into the database at
//! startup and run as durable tickets of kind `cron`, in a conversation of the
//! bot.

use std::time::Duration;

use chrono::{DateTime, Local};
use croner::Cron;
use croner::parser::{CronParser, Seconds, Year};
use veloce_memory::Store;
use veloce_proto::{CronJob, CronSpec, TaskInfo};

/// The kind of the durable tickets of a cron run.
pub const KIND: &str = "cron";
/// Between two looks at the due jobs, by the server watcher.
pub const TICK: Duration = Duration::from_secs(30);
/// Tickets of a kind kept in a conversation, the older ones purged at each run.
pub const PRUNE_TICKETS: usize = 50;
/// Messages kept in the conversation of a cron job, the older ones purged.
pub const PRUNE_MESSAGES: usize = 200;

/// Whether `name` can name a job: the id is `<bot>/<name>`, shown as it is.
pub fn validate_name(name: &str) -> Result<(), String> {
    let plain = !name.is_empty()
        && name == name.trim()
        && !name.contains('/')
        && !name.chars().any(char::is_control);
    if !plain {
        return Err(format!(
            "invalid job name `{name}`: empty, with a `/` or a line break, or with spaces around"
        ));
    }
    Ok(())
}

/// A schedule of five fields: minute, hour, day of the month, month, day of
/// the week. The seconds and the year the crate reads by default are
/// refused: the watcher looks every [`TICK`], and a schedule with a year ends.
fn parse(schedule: &str) -> Result<Cron, String> {
    // croner turns `@hourly` into five fields before counting them.
    if schedule.contains('@') {
        return Err(format!(
            "invalid schedule `{schedule}`: five fields, no `@` shortcut"
        ));
    }
    CronParser::builder()
        .seconds(Seconds::Disallowed)
        .year(Year::Disallowed)
        .build()
        .parse(schedule)
        .map_err(|e| format!("invalid schedule `{schedule}`: {e}"))
}

/// Whether `schedule` is a cron expression of five fields that occurs again:
/// `0 0 31 2 *` reads well and never comes.
pub fn validate_schedule(schedule: &str) -> Result<(), String> {
    next_run(schedule, Local::now()).map(drop)
}

/// The first occurrence of `schedule` strictly after `from`, in unix
/// seconds. The timezone is the local one of the server.
pub fn next_run(schedule: &str, from: DateTime<Local>) -> Result<i64, String> {
    parse(schedule)?
        .find_next_occurrence(&from, false)
        .map(|next| next.timestamp())
        .map_err(|e| format!("schedule `{schedule}`: {e}"))
}

/// Whether the table can run — a name, something to ask, a schedule that
/// occurs again — and then its next occurrence, in unix seconds.
pub(crate) fn upcoming(spec: &CronSpec) -> Result<i64, String> {
    validate_name(&spec.name)?;
    if spec.prompt.trim().is_empty() {
        return Err(format!("cron job `{}`: its prompt is empty", spec.name));
    }
    if let Some(title) = &spec.title {
        if title.trim().is_empty() || title.chars().any(char::is_control) {
            return Err(format!(
                "cron job `{}`: its title is empty or has a line break",
                spec.name
            ));
        }
        if spec
            .conversation
            .as_deref()
            .is_some_and(|named| !named.trim().is_empty())
        {
            return Err(format!(
                "cron job `{}`: `title` opens a new conversation at each run, \
                 `conversation` names one: keep only one of them",
                spec.name
            ));
        }
    }
    next_run(&spec.schedule, Local::now())
}

/// The enabled jobs whose next run is past, at `now` (unix seconds).
pub fn due(jobs: &[CronJob], now: i64) -> Vec<CronJob> {
    jobs.iter()
        .filter(|job| job.enabled && job.next_run.is_some_and(|next| next <= now))
        .cloned()
        .collect()
}

/// The input of a ticket, as the registry keeps it: cut at 2000 bytes, on a
/// char boundary (see `veloce_memory`'s `insert_task`).
const MAX_INPUT: usize = 2000;

fn as_kept(prompt: &str) -> &str {
    let mut end = prompt.len().min(MAX_INPUT);
    while !prompt.is_char_boundary(end) {
        end -= 1;
    }
    &prompt[..end]
}

/// The job a `cron` ticket was a run of. The ticket of its last run names
/// it for sure; an older one is the job of the same bot, in the same
/// conversation, that asks exactly what the ticket asked — never one whose
/// prompt only starts the same way, and never on an empty input. Two such
/// jobs are ambiguous: none is chosen.
pub(crate) fn job_of_ticket<'a>(
    jobs: &'a [CronJob],
    ticket: &TaskInfo,
    input: &str,
) -> Result<&'a CronJob, String> {
    if let Some(job) = jobs.iter().find(|job| job.last_ticket == Some(ticket.id)) {
        return Ok(job);
    }
    let gone = || format!("ticket #{}: its cron job no longer exists", ticket.id);
    if input.trim().is_empty() {
        return Err(gone());
    }
    let mut same = jobs.iter().filter(|job| {
        job.bot == ticket.target
            && job.conversation == Some(ticket.conversation)
            && as_kept(&job.prompt) == input
    });
    match (same.next(), same.next()) {
        (Some(job), None) => Ok(job),
        (None, _) => Err(gone()),
        (Some(_), Some(_)) => Err(format!(
            "ticket #{}: several cron jobs ask the same, run the one you mean",
            ticket.id
        )),
    }
}

/// Unix time, in seconds.
pub(crate) fn unix_now() -> i64 {
    std::time::UNIX_EPOCH
        .elapsed()
        .map_or(0, |d| d.as_secs() as i64)
}

/// The title of the conversation a run opens: `{date}` is its day, in the
/// timezone of the server.
pub(crate) fn dated(title: &str, day: DateTime<Local>) -> String {
    title
        .trim()
        .replace("{date}", &day.format("%Y-%m-%d").to_string())
}

/// The conversation of `bot` a table names, by id or by title; `None` if it
/// names none, or none of this bot. A job never writes in the conversation
/// of another bot: the turn would be that bot's, under its rights.
pub(crate) fn resolve_conversation(
    store: &Store,
    bot: &str,
    declared: Option<&str>,
) -> Option<i64> {
    let declared = declared.map(str::trim).filter(|named| !named.is_empty())?;
    if let Ok(id) = declared.parse::<i64>()
        && let Ok(Some(found)) = store.conversation(id)
        && found.bot == bot
    {
        return Some(id);
    }
    store
        .conversations()
        .ok()?
        .into_iter()
        .find(|c| c.bot == bot && c.title == declared)
        .map(|c| c.id)
}

/// Syncs the `[[cron]]` tables of one bot file into the database: each spec is
/// upserted under `<bot>/<name>`, a job whose schedule changed or whose next run
/// is past gets one from now, and the jobs of the bot absent from the specs are
/// disabled, their history kept. A `catch_up` job keeps a next run already past:
/// what passed while the server was down is run once, as soon as the watcher
/// ticks. Returns the jobs of the bot.
pub fn sync(store: &Store, bot: &str, specs: &[CronSpec]) -> Result<Vec<CronJob>, String> {
    for spec in specs {
        let id = format!("{bot}/{}", spec.name);
        let before = store.cronjob(&id)?;
        sync_one(store, bot, spec)?;
        // An occurrence passed while no server ran, and is not caught up.
        if let (Some(old), Some(new)) = (before, store.cronjob(&id)?)
            && old.enabled
            && new.enabled
            && old.schedule == new.schedule
            && old.next_run != new.next_run
            && let Some(at) = old.next_run.filter(|at| *at <= unix_now())
        {
            store.set_cronjob_missed(&id, at, None)?;
        }
    }
    // A job removed from the file is disabled, not deleted: its tickets and
    // its run state stay.
    for old in store.cronjobs()?.into_iter().filter(|job| job.bot == bot) {
        if !specs.iter().any(|spec| spec.name == old.name) {
            store.set_cronjob_enabled(&old.id, false)?;
        }
    }
    Ok(store
        .cronjobs()?
        .into_iter()
        .filter(|job| job.bot == bot)
        .collect())
}

/// Syncs one `[[cron]]` table, as [`sync`] does for each of a file.
pub(crate) fn sync_one(store: &Store, bot: &str, spec: &CronSpec) -> Result<(), String> {
    let now = unix_now();
    let id = format!("{bot}/{}", spec.name);
    // A table that cannot run is reported and left out: the other jobs
    // of the file are still synced. The job it declared until now is
    // disabled, rather than run on with what the file no longer says.
    let next = match upcoming(spec) {
        Ok(next) => next,
        Err(e) => {
            eprintln!("cron job {id} left out: {e}");
            store.set_cronjob_enabled(&id, false)?;
            return Ok(());
        }
    };
    let existing = store.cronjob(&id)?;
    let changed = existing
        .as_ref()
        .is_some_and(|job| job.schedule != spec.schedule);
    // The conversation the table names wins once it exists: a table
    // edited to name another one is followed.
    let declared = resolve_conversation(store, bot, spec.conversation.as_deref());
    if let (Some(named), None) = (&spec.conversation, declared)
        && !named.trim().is_empty()
    {
        eprintln!("cron job {id}: no conversation `{named}` of {bot}, it keeps its own");
    }
    let mut job = CronJob {
        id: id.clone(),
        bot: bot.to_owned(),
        name: spec.name.clone(),
        schedule: spec.schedule.clone(),
        prompt: spec.prompt.clone(),
        // The run state of an existing job is kept; a new job starts on
        // the conversation its table names, if any.
        conversation: declared.or(existing.as_ref().and_then(|job| job.conversation)),
        // Dedicated is run state too: kept as it is, never downgraded.
        dedicated: existing.as_ref().is_some_and(|job| job.dedicated),
        title: spec.title.clone(),
        enabled: spec.enabled,
        catch_up: spec.catch_up,
        on_overlap: spec.on_overlap,
        last_run: existing.as_ref().and_then(|job| job.last_run),
        next_run: existing.as_ref().and_then(|job| job.next_run),
        last_ticket: existing.as_ref().and_then(|job| job.last_ticket),
        missed_run: existing.as_ref().and_then(|job| job.missed_run),
        missed_why: existing.as_ref().and_then(|job| job.missed_why.clone()),
    };
    let stale = job.next_run.is_none_or(|next| next <= now);
    // A `catch_up` job keeps a next run already past: the occurrence
    // missed while the server was down runs once, as soon as the watcher
    // ticks. A changed schedule always gets a next run from now, and so
    // does a job enabled again: what passed while it was disabled was
    // not missed.
    let caught_up = job.enabled
        && job.catch_up
        && !changed
        && existing.as_ref().is_some_and(|old| old.enabled)
        && job.next_run.is_some_and(|next| next < now);
    if job.enabled && !caught_up && (existing.is_none() || changed || stale) {
        job.next_run = Some(next);
    } else if changed && !job.enabled {
        // Computed from the new schedule once the job is enabled again.
        job.next_run = None;
    }
    let moved = existing
        .as_ref()
        .is_some_and(|old| old.next_run != job.next_run);
    // The table no longer names a conversation: the job leaves the one
    // it shared, and gets one of its own at its next run. The upsert
    // keeps the conversation of a job it knows, so the row is written
    // afresh, with its whole run state.
    let undeclared = spec
        .conversation
        .as_deref()
        .is_none_or(|named| named.trim().is_empty());
    // So does one that opened a conversation at each run and no longer does.
    let released = undeclared
        && existing.as_ref().is_some_and(|old| {
            old.conversation.is_some()
                && (!old.dedicated || (old.title.is_some() && spec.title.is_none()))
        });
    if released {
        (job.conversation, job.dedicated) = (None, false);
        store.delete_cronjob(&job.id)?;
    }
    store.upsert_cronjob(&job)?;
    if moved {
        store.set_cronjob_next_run(&job.id, job.next_run)?;
    }
    if let (Some(old), Some(declared)) = (&existing, declared)
        && (old.conversation != Some(declared) || old.dedicated)
    {
        // Named by the table, the conversation is shared: its history
        // is not purged, were it the one created for the job.
        store.set_cronjob_conversation(&job.id, declared, false)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use veloce_proto::Overlap;

    /// A day of January 2026, at an hour without any daylight-saving change.
    fn at(day: u32, hour: u32, minute: u32) -> DateTime<Local> {
        Local
            .with_ymd_and_hms(2026, 1, day, hour, minute, 0)
            .unwrap()
    }

    #[test]
    fn next_occurrences() {
        // January 2026: the 5th is a Monday, the 9th a Friday, the 12th a Monday.
        let cases: &[(&str, DateTime<Local>, DateTime<Local>)] = &[
            ("*/5 * * * *", at(5, 8, 59), at(5, 9, 0)),
            // Strictly after: an occurrence at `from` itself is not taken.
            ("0 9 * * MON-FRI", at(5, 9, 0), at(6, 9, 0)),
            ("0 9 * * MON-FRI", at(9, 9, 0), at(12, 9, 0)),
            ("0 9,17 * * *", at(5, 8, 0), at(5, 9, 0)),
            ("0 9,17 * * *", at(5, 9, 0), at(5, 17, 0)),
            ("0 9,17 * * *", at(5, 17, 0), at(6, 9, 0)),
        ];
        for (schedule, from, expected) in cases {
            assert_eq!(
                next_run(schedule, *from).unwrap(),
                expected.timestamp(),
                "{schedule} from {from}"
            );
        }
    }

    #[test]
    fn invalid_schedule() {
        assert!(validate_schedule("*/5 * * * *").is_ok());
        assert!(validate_schedule("nope").is_err());
        assert!(next_run("nope", Local::now()).is_err());
    }

    fn job(id: &str, next_run: Option<i64>) -> CronJob {
        CronJob {
            id: id.into(),
            bot: "atlas".into(),
            name: id.into(),
            schedule: "*/5 * * * *".into(),
            prompt: "p".into(),
            conversation: None,
            dedicated: false,
            title: None,
            enabled: true,
            catch_up: false,
            on_overlap: Overlap::Skip,
            last_run: None,
            next_run,
            last_ticket: None,
            missed_run: None,
            missed_why: None,
        }
    }

    fn ticket(id: i64, conversation: i64) -> TaskInfo {
        TaskInfo {
            id,
            conversation,
            caller: "atlas".into(),
            target: "atlas".into(),
            thread: None,
            kind: KIND.into(),
            state: veloce_proto::TaskState::Done,
            created: 0,
            ended: None,
            result: None,
            is_error: None,
        }
    }

    #[test]
    fn a_ticket_names_its_own_job_and_no_other() {
        let mut short = job("atlas/short", None);
        short.prompt = "the report".into();
        short.conversation = Some(7);
        let mut long = job("atlas/long", None);
        long.prompt = "the report of the day".into();
        long.conversation = Some(7);
        long.last_ticket = Some(3);
        let jobs = [long.clone(), short.clone()];
        // The ticket of the last run names its job.
        assert_eq!(
            job_of_ticket(&jobs, &ticket(3, 7), "x").unwrap().id,
            long.id
        );
        // An older one: the exact prompt, not one that starts the same way.
        let found = job_of_ticket(&jobs, &ticket(1, 7), "the report").unwrap();
        assert_eq!(found.id, short.id);
        // Another conversation, or an empty input, names none.
        assert!(job_of_ticket(&jobs, &ticket(1, 8), "the report").is_err());
        assert!(job_of_ticket(&[short.clone()], &ticket(1, 7), "").is_err());
        // Two jobs asking the same: none is picked.
        let mut twin = short.clone();
        twin.id = "atlas/twin".into();
        let twins = [short.clone(), twin];
        let err = job_of_ticket(&twins, &ticket(1, 7), "the report");
        assert!(err.unwrap_err().contains("several"));
        // A long prompt is kept cut in the ticket: it still matches.
        let mut wordy = short;
        wordy.prompt = "é".repeat(1500);
        let kept = as_kept(&wordy.prompt).to_owned();
        assert!(kept.len() <= MAX_INPUT && kept.len() < wordy.prompt.len());
        let found = job_of_ticket(std::slice::from_ref(&wordy), &ticket(1, 7), &kept);
        assert_eq!(found.unwrap().id, wordy.id);
    }

    #[test]
    fn a_title_takes_the_day_and_excludes_a_conversation() {
        assert_eq!(dated(" Audit ({date}) ", at(5, 4, 0)), "Audit (2026-01-05)");
        assert_eq!(dated("Audit", at(5, 4, 0)), "Audit");
        let mut titled = spec("audit", "0 4 * * *");
        titled.title = Some("Audit ({date})".into());
        assert!(upcoming(&titled).is_ok());
        titled.conversation = Some("12".into());
        assert!(upcoming(&titled).is_err());
        titled.conversation = None;
        for bad in ["", "  ", "a\nb"] {
            titled.title = Some(bad.into());
            assert!(upcoming(&titled).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn due_picks_the_enabled_and_past() {
        let jobs = vec![
            job("a", Some(100)),
            CronJob {
                enabled: false,
                ..job("b", Some(100))
            },
            job("c", Some(200)),
            job("d", None),
        ];
        let due_jobs = due(&jobs, 150);
        let picked: Vec<&str> = due_jobs.iter().map(|j| j.id.as_str()).collect();
        assert_eq!(picked, ["a"]);
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("veloce-cron-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn spec(name: &str, schedule: &str) -> CronSpec {
        CronSpec {
            name: name.into(),
            schedule: schedule.into(),
            prompt: format!("prompt of {name}"),
            conversation: None,
            title: None,
            enabled: true,
            catch_up: false,
            on_overlap: Overlap::Skip,
        }
    }

    #[test]
    fn sync_upserts_and_disables() {
        let dir = scratch("sync");
        let store = Store::open(&dir.join("veloce.db")).unwrap();
        // A new job is inserted, with a next run. A yearly schedule keeps
        // it far enough that no sync of the test finds it stale.
        let jobs = sync(&store, "atlas", &[spec("yearly", "0 9 1 1 *")]).unwrap();
        assert_eq!(jobs.len(), 1);
        assert!(jobs[0].enabled);
        assert!(jobs[0].next_run.is_some());
        // The same file again keeps the run state.
        let again = sync(&store, "atlas", &[spec("yearly", "0 9 1 1 *")]).unwrap();
        assert_eq!(again[0].next_run, jobs[0].next_run);
        // A changed schedule moves the next run.
        let changed = sync(&store, "atlas", &[spec("yearly", "0 10 1 1 *")]).unwrap();
        assert_eq!(changed[0].schedule, "0 10 1 1 *");
        assert_ne!(changed[0].next_run, jobs[0].next_run);
        // Removed from the file: disabled, not deleted.
        let emptied = sync(&store, "atlas", &[]).unwrap();
        assert_eq!(emptied.len(), 1);
        assert!(!emptied[0].enabled);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sync_leaves_out_a_bad_table_and_follows_the_declared_conversation() {
        let dir = scratch("bad-table");
        let store = Store::open(&dir.join("veloce.db")).unwrap();
        let jobs = sync(
            &store,
            "atlas",
            &[
                spec("good", "0 9 1 1 *"),
                spec("bad", "nope"),
                spec("a/b", "0 9 1 1 *"),
            ],
        )
        .unwrap();
        let names: Vec<&str> = jobs.iter().map(|job| job.name.as_str()).collect();
        assert_eq!(names, ["good"]);
        // The table names a conversation: the job follows it, shared.
        let conv = store.create_conversation("atlas", None).unwrap();
        let named = CronSpec {
            conversation: Some(conv.id.to_string()),
            ..spec("good", "0 9 1 1 *")
        };
        let jobs = sync(&store, "atlas", &[named]).unwrap();
        assert_eq!(jobs[0].conversation, Some(conv.id));
        assert!(!jobs[0].dedicated);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_table_that_no_longer_names_a_conversation_leaves_it() {
        let dir = scratch("released");
        let store = Store::open(&dir.join("veloce.db")).unwrap();
        let conv = store.create_conversation("atlas", None).unwrap();
        let named = CronSpec {
            conversation: Some(conv.id.to_string()),
            ..spec("daily", "0 9 1 1 *")
        };
        let jobs = sync(&store, "atlas", &[named]).unwrap();
        assert_eq!(jobs[0].conversation, Some(conv.id));
        store
            .set_cronjob_run("atlas/daily", 100, jobs[0].next_run.unwrap(), 4)
            .unwrap();
        // The line is taken out of the table: the shared conversation is
        // left, the run state kept.
        let jobs = sync(&store, "atlas", &[spec("daily", "0 9 1 1 *")]).unwrap();
        assert_eq!(jobs[0].conversation, None);
        assert!(!jobs[0].dedicated);
        assert_eq!(jobs[0].last_run, Some(100));
        assert_eq!(jobs[0].last_ticket, Some(4));
        // A conversation of its own is kept, as before.
        store
            .set_cronjob_conversation("atlas/daily", conv.id, true)
            .unwrap();
        let jobs = sync(&store, "atlas", &[spec("daily", "0 9 1 1 *")]).unwrap();
        assert_eq!(jobs[0].conversation, Some(conv.id));
        assert!(jobs[0].dedicated);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_name_is_plain() {
        assert!(validate_name("daily-report").is_ok());
        for bad in ["", " ", "a/b", " daily", "daily ", "two\nlines"] {
            assert!(validate_name(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_schedule_has_five_fields_and_occurs_again() {
        // Seconds and years are refused: the watcher looks every 30 s, and
        // a schedule with a year ends.
        assert!(validate_schedule("* * * * * *").is_err());
        assert!(next_run("*/10 * * * * *", Local::now()).is_err());
        assert!(validate_schedule("0 0 9 25 12 * 2030").is_err());
        assert!(validate_schedule("@hourly").is_err());
        assert!(validate_schedule("@reboot").is_err());
        assert!(validate_schedule("0 9 * * 1-5").is_ok());
        // Read well, never comes.
        assert!(validate_schedule("0 0 31 2 *").is_err());
    }

    #[test]
    fn a_job_never_writes_in_the_conversation_of_another_bot() {
        let dir = scratch("other-bot");
        let store = Store::open(&dir.join("veloce.db")).unwrap();
        let own = store.create_conversation("atlas", None).unwrap();
        let other = store.create_conversation("cesar", None).unwrap();
        store.rename(other.id, "notes").unwrap();
        let named = |text: &str| resolve_conversation(&store, "atlas", Some(text));
        assert_eq!(named(&own.id.to_string()), Some(own.id));
        // By id or by title, the conversation of another bot is not found.
        assert_eq!(named(&other.id.to_string()), None);
        assert_eq!(named("notes"), None);
        // An empty text names none, not a conversation without a title.
        assert_eq!(named(""), None);
        assert_eq!(resolve_conversation(&store, "atlas", None), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_table_that_no_longer_runs_disables_its_job() {
        let dir = scratch("gone-bad");
        let store = Store::open(&dir.join("veloce.db")).unwrap();
        sync(&store, "atlas", &[spec("daily", "0 9 * * *")]).unwrap();
        // The schedule of the file no longer reads: the job does not run on
        // with the old one.
        let jobs = sync(&store, "atlas", &[spec("daily", "nope")]).unwrap();
        assert!(!jobs[0].enabled);
        assert_eq!(jobs[0].schedule, "0 9 * * *");
        // A table without a prompt asks nothing: it is left out too.
        let mute = CronSpec {
            prompt: " ".into(),
            ..spec("mute", "0 9 * * *")
        };
        let jobs = sync(&store, "atlas", &[spec("daily", "nope"), mute]).unwrap();
        assert_eq!(jobs.len(), 1);
        // Corrected, the table runs again.
        let jobs = sync(&store, "atlas", &[spec("daily", "0 10 * * *")]).unwrap();
        assert!(jobs[0].enabled);
        assert_eq!(jobs[0].schedule, "0 10 * * *");
        assert!(jobs[0].next_run.is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_job_enabled_again_does_not_catch_up() {
        let dir = scratch("enabled-again");
        let store = Store::open(&dir.join("veloce.db")).unwrap();
        // Disabled with `catch_up`, its next run passed an hour ago.
        let past = unix_now() - 3600;
        let mut off = job("atlas/weekly", Some(past));
        off.name = "weekly".into();
        off.catch_up = true;
        off.enabled = false;
        store.upsert_cronjob(&off).unwrap();
        let on = CronSpec {
            catch_up: true,
            ..spec("weekly", "*/5 * * * *")
        };
        let jobs = sync(&store, "atlas", &[on]).unwrap();
        // What passed while it was disabled was not missed: the next run is
        // counted from now.
        assert!(jobs[0].enabled);
        assert!(jobs[0].next_run.is_some_and(|next| next > past));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sync_keeps_the_missed_run_of_a_catch_up_job() {
        let dir = scratch("catch-up");
        let store = Store::open(&dir.join("veloce.db")).unwrap();
        // Two jobs whose next run passed while the server was down, written
        // as a stop would leave them.
        let past = unix_now() - 3600;
        let mut caught = job("atlas/caught", Some(past));
        caught.name = "caught".into();
        caught.catch_up = true;
        store.upsert_cronjob(&caught).unwrap();
        let mut plain = job("atlas/plain", Some(past));
        plain.name = "plain".into();
        store.upsert_cronjob(&plain).unwrap();
        let specs = [
            CronSpec {
                catch_up: true,
                ..spec("caught", "*/5 * * * *")
            },
            spec("plain", "*/5 * * * *"),
        ];
        let jobs = sync(&store, "atlas", &specs).unwrap();
        // `catch_up` keeps the past next run: the watcher runs it once at once.
        let caught = jobs.iter().find(|job| job.name == "caught").unwrap();
        assert_eq!(caught.next_run, Some(past));
        // Without it, the next run is computed from now.
        let plain = jobs.iter().find(|job| job.name == "plain").unwrap();
        assert!(plain.next_run.is_some_and(|next| next > past));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
