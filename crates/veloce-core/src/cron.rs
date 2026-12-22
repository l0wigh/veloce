//! Cron jobs: the `[[cron]]` tables of a bot file, asking the bot something at
//! each occurrence of a schedule. The jobs are synced into the database at
//! startup and run as durable tickets of kind `cron`, in a conversation of the
//! bot.

use std::str::FromStr;
use std::time::Duration;

use chrono::{DateTime, Local};
use croner::Cron;
use veloce_memory::Store;
use veloce_proto::{CronJob, CronSpec};

/// The kind of the durable tickets of a cron run.
pub const KIND: &str = "cron";
/// Between two looks at the due jobs, by the server watcher.
pub const TICK: Duration = Duration::from_secs(30);
/// Tickets of a kind kept in a conversation, the older ones purged at each run.
pub const PRUNE_TICKETS: usize = 50;
/// Messages kept in the conversation of a cron job, the older ones purged.
pub const PRUNE_MESSAGES: usize = 200;

/// Whether `schedule` is a valid cron expression.
pub fn validate_schedule(schedule: &str) -> Result<(), String> {
    Cron::from_str(schedule)
        .map(drop)
        .map_err(|e| format!("invalid schedule `{schedule}`: {e}"))
}

/// The first occurrence of `schedule` strictly after `from`, in unix
/// seconds. The timezone is the local one of the server.
pub fn next_run(schedule: &str, from: DateTime<Local>) -> Result<i64, String> {
    let cron =
        Cron::from_str(schedule).map_err(|e| format!("invalid schedule `{schedule}`: {e}"))?;
    cron.find_next_occurrence(&from, false)
        .map(|next| next.timestamp())
        .map_err(|e| format!("schedule `{schedule}`: {e}"))
}

/// The enabled jobs whose next run is past, at `now` (unix seconds).
pub fn due(jobs: &[CronJob], now: i64) -> Vec<CronJob> {
    jobs.iter()
        .filter(|job| job.enabled && job.next_run.is_some_and(|next| next <= now))
        .cloned()
        .collect()
}

/// Unix time, in seconds.
pub(crate) fn unix_now() -> i64 {
    std::time::UNIX_EPOCH
        .elapsed()
        .map_or(0, |d| d.as_secs() as i64)
}

/// The conversation a table names, by id or by title; `None` if it names none
/// or none that exists.
pub(crate) fn resolve_conversation(store: &Store, declared: Option<&str>) -> Option<i64> {
    let declared = declared?;
    if let Ok(id) = declared.parse::<i64>()
        && let Ok(Some(_)) = store.conversation(id)
    {
        return Some(id);
    }
    store
        .conversations()
        .ok()?
        .into_iter()
        .find(|c| c.title == declared)
        .map(|c| c.id)
}

/// Syncs the `[[cron]]` tables of one bot file into the database: each spec is
/// upserted under `<bot>/<name>`, a job whose schedule changed or whose next run
/// is past gets one from now, and the jobs of the bot absent from the specs are
/// disabled, their history kept. A `catch_up` job keeps a next run already past:
/// what passed while the server was down is run once, as soon as the watcher
/// ticks. Returns the jobs of the bot.
pub fn sync(store: &Store, bot: &str, specs: &[CronSpec]) -> Result<Vec<CronJob>, String> {
    let now = unix_now();
    for spec in specs {
        let id = format!("{bot}/{}", spec.name);
        let existing = store.cronjob(&id)?;
        let changed = existing
            .as_ref()
            .is_some_and(|job| job.schedule != spec.schedule);
        let mut job = CronJob {
            id: id.clone(),
            bot: bot.to_owned(),
            name: spec.name.clone(),
            schedule: spec.schedule.clone(),
            prompt: spec.prompt.clone(),
            // The run state of an existing job is kept; a new job starts on
            // the conversation its table names, if any.
            conversation: existing
                .as_ref()
                .and_then(|job| job.conversation)
                .or_else(|| resolve_conversation(store, spec.conversation.as_deref())),
            // Dedicated is run state too: kept as it is, never downgraded.
            dedicated: existing.as_ref().is_some_and(|job| job.dedicated),
            enabled: spec.enabled,
            catch_up: spec.catch_up,
            on_overlap: spec.on_overlap,
            last_run: existing.as_ref().and_then(|job| job.last_run),
            next_run: existing.as_ref().and_then(|job| job.next_run),
            last_ticket: existing.as_ref().and_then(|job| job.last_ticket),
        };
        let stale = job.next_run.is_none_or(|next| next <= now);
        // A `catch_up` job keeps a next run already past: the occurrence
        // missed while the server was down runs once, as soon as the watcher
        // ticks. A changed schedule always gets a next run from now.
        let caught_up = job.enabled
            && job.catch_up
            && !changed
            && job.next_run.is_some_and(|next| next < now);
        if job.enabled && !caught_up && (existing.is_none() || changed || stale) {
            job.next_run = Some(next_run(&job.schedule, Local::now())?);
        }
        let moved = existing
            .as_ref()
            .is_some_and(|old| old.next_run != job.next_run);
        store.upsert_cronjob(&job)?;
        if moved {
            store.set_cronjob_next_run(&job.id, job.next_run)?;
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
                next_run(schedule, from.clone()).unwrap(),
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
            enabled: true,
            catch_up: false,
            on_overlap: Overlap::Skip,
            last_run: None,
            next_run,
            last_ticket: None,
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
