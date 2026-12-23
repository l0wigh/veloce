//! The `cron` tool: a bot manages the cron jobs of its own file, under its
//! policy. The jobs are declared in the `[[cron]]` tables of the file and
//! kept in the database; the hub writes both, so a change made here survives
//! the sync of the next startup (see [`crate::cron::sync`]).

use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use futures::future::{BoxFuture, FutureExt};
use serde_json::{Value, json};
use veloce_policy::Access;
use veloce_proto::{CronJob, CronSpec, Overlap, ToolDef};
use veloce_tools::{Call, Context, Tool};

use crate::hub::Hub;

/// The name of the tool.
pub(crate) const CRON: &str = "cron";

/// The hub that runs the jobs, wired by [`wire`] when the server starts its
/// scheduler: a tool, built with the agent, has no other way to reach it.
static HUB: Mutex<Option<Weak<Hub>>> = Mutex::new(None);

/// Remembers the hub that runs the cron jobs. Called by the hub itself when
/// its scheduler starts; the last server to start wins.
pub(crate) fn wire(hub: &Arc<Hub>) {
    *lock(&HUB) = Some(Arc::downgrade(hub));
}

/// A poisoned lock still holds usable data.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The hub the tool talks to, while a server runs the scheduler.
fn hub() -> Result<Arc<Hub>, String> {
    let guard = lock(&HUB);
    guard
        .as_ref()
        .and_then(Weak::upgrade)
        .ok_or_else(|| "the scheduler is not running here".into())
}

/// Manages the cron jobs of one bot.
pub(crate) struct CronTool {
    bot: String,
}

impl CronTool {
    pub(crate) fn new(bot: &str) -> Self {
        Self {
            bot: bot.to_owned(),
        }
    }
}

impl Tool for CronTool {
    fn def(&self) -> ToolDef {
        ToolDef {
            name: CRON.into(),
            description: "Manage your cron jobs, the `[[cron]]` tables of your own bot file. \
                          `list` shows them; `add` creates one (name, schedule, prompt, and \
                          optionally conversation or title, enabled, catch_up, on_overlap); `remove` deletes \
                          one; `enable` sets whether one runs; `run` starts one now. At each \
                          occurrence of its schedule, a job asks you its prompt in its \
                          conversation.".into(),
            schema: json!({
                "type": "object",
                "properties": {
                    "action": {"type": "string", "enum": ["list", "add", "remove", "enable", "run"]},
                    "name": {"type": "string", "description": "unique name of the job, within your bot file"},
                    "schedule": {"type": "string", "description": "cron expression of 5 fields, in the server timezone"},
                    "prompt": {"type": "string", "description": "what you are asked at each run"},
                    "conversation": {"type": "string", "description": "id or title of the conversation to write in; absent, a dedicated one is created at the first run"},
                    "title": {"type": "string", "description": "instead of `conversation`: each run opens a new one with this title, `{date}` being the day"},
                    "enabled": {"type": "boolean"},
                    "catch_up": {"type": "boolean"},
                    "on_overlap": {"type": "string", "enum": ["skip", "allow"]},
                },
                "required": ["action"],
            }),
        }
    }

    /// `list` and `run` only read or trigger the jobs of the bot itself, like
    /// `job` reads its own background work: `Talk`. `add`, `remove` and
    /// `enable` change what the bot is configured to do, like the bot management
    /// tools: `Manage`. The subject the rules match is the bot name.
    fn access(&self, args: &Value, _: &Context) -> Result<Access, String> {
        match args["action"].as_str() {
            Some("list") | Some("run") => Ok(Access::Talk(self.bot.clone())),
            Some("add") | Some("remove") | Some("enable") => Ok(Access::Manage(self.bot.clone())),
            _ => Err("`action` required: list, add, remove, enable or run".into()),
        }
    }

    fn run(&self, call: Call, _: Context) -> BoxFuture<'static, Result<String, String>> {
        let bot = self.bot.clone();
        async move {
            let hub = hub()?;
            let args = &call.args;
            match args["action"].as_str() {
                Some("list") => list_jobs(&hub, &bot),
                Some("add") => add_job(&hub, &bot, args),
                Some("remove") => remove_job(&hub, &bot, args),
                Some("enable") => enable_job(&hub, &bot, args),
                Some("run") => run_job(&hub, &bot, args).await,
                _ => Err("`action` required: list, add, remove, enable or run".into()),
            }
        }
        .boxed()
    }
}

fn arg<'a>(args: &'a Value, name: &str) -> Result<&'a str, String> {
    args[name]
        .as_str()
        .ok_or_else(|| format!("argument `{name}` (string) required"))
}

/// The jobs of `bot`, one per line.
fn list_jobs(hub: &Hub, bot: &str) -> Result<String, String> {
    let jobs: Vec<CronJob> = hub
        .cronjobs()
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|job| job.bot == bot)
        .collect();
    if jobs.is_empty() {
        return Ok("no cron job".into());
    }
    Ok(jobs.iter().map(describe).collect::<Vec<_>>().join("\n"))
}

fn describe(job: &CronJob) -> String {
    let state = if job.enabled { "enabled" } else { "disabled" };
    let next = job.next_run.map_or_else(
        || "no next run".to_owned(),
        |next| {
            chrono::DateTime::from_timestamp(next, 0).map_or_else(
                || format!("next run at {next} (unix seconds)"),
                |d| {
                    format!(
                        "next run at {}",
                        d.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M")
                    )
                },
            )
        },
    );
    format!("{} (`{}`): {state}, {next}", job.name, job.schedule)
}

fn add_job(hub: &Hub, bot: &str, args: &Value) -> Result<String, String> {
    let name = arg(args, "name")?;
    let schedule = arg(args, "schedule")?;
    let prompt = arg(args, "prompt")?;
    let spec = CronSpec {
        name: name.to_owned(),
        schedule: schedule.to_owned(),
        prompt: prompt.to_owned(),
        conversation: args["conversation"].as_str().map(str::to_owned),
        title: args["title"].as_str().map(str::to_owned),
        enabled: args["enabled"].as_bool().unwrap_or(true),
        catch_up: args["catch_up"].as_bool().unwrap_or(false),
        on_overlap: match args["on_overlap"].as_str() {
            Some("allow") => Overlap::Allow,
            Some("skip") | None => Overlap::Skip,
            Some(other) => return Err(format!("`on_overlap`: skip or allow, not `{other}`")),
        },
    };
    hub.add_cron_job(bot, spec).map_err(|e| e.to_string())?;
    Ok(format!("cron job `{name}` added (`{schedule}`)"))
}

fn remove_job(hub: &Hub, bot: &str, args: &Value) -> Result<String, String> {
    let name = arg(args, "name")?;
    hub.remove_cron_job(&format!("{bot}/{name}"))
        .map_err(|e| e.to_string())?;
    Ok(format!("cron job `{name}` removed; its tickets are kept"))
}

fn enable_job(hub: &Hub, bot: &str, args: &Value) -> Result<String, String> {
    let name = arg(args, "name")?;
    let enabled = args["enabled"]
        .as_bool()
        .ok_or("argument `enabled` (boolean) required")?;
    hub.set_cron_job_enabled(&format!("{bot}/{name}"), enabled)
        .map_err(|e| e.to_string())?;
    Ok(format!(
        "cron job `{name}` {}",
        if enabled { "enabled" } else { "disabled" }
    ))
}

/// Starts the job now, through the hub that runs the scheduler.
async fn run_job(hub: &Hub, bot: &str, args: &Value) -> Result<String, String> {
    let name = arg(args, "name")?;
    let info = hub
        .run_cron(&format!("{bot}/{name}"))
        .await
        .map_err(|e| e.to_string())?;
    Ok(format!("cron job `{name}` started: ticket #{}", info.id))
}
