//! `subagent`: copies of the calling bot, as it runs now, on a task of their
//! own. They go through the same [`Consultation`] as another bot.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use futures::future::{BoxFuture, FutureExt};
use serde_json::{Value, json};
use tokio::sync::{Semaphore, mpsc};
use veloce_memory::split_line;
use veloce_policy::Access;
use veloce_proto::{Event, ToolCall, ToolDef};
use veloce_tools::{Call, Context, Tool};

use super::{Agent, Desk, Origin};
use crate::later::Consultation;
use crate::team::Team;

pub(crate) const SUBAGENT: &str = "subagent";

/// At once in one turn, consulted bots included.
pub(crate) const AT_ONCE: usize = 4;

/// All a copy may use, among the tools of the bot: a tool added later is not
/// given unless listed here.
const TOOLS: &[&str] = &[
    "read",
    "glob",
    "grep",
    "write",
    "edit",
    "shell",
    "http_fetch",
    "web_search",
    "job",
    "memory_search",
    "doc_read",
    "skill_load",
];

/// Read by the model.
const ROLE: &str = "\nYou are a subagent: do the task you are given. Only your last message \
                    comes back to the one who asked.";

/// What the copies of one turn share.
pub(crate) struct Crew {
    slots: Arc<Semaphore>,
    started: AtomicU32,
}

impl Default for Crew {
    fn default() -> Self {
        Self {
            slots: Arc::new(Semaphore::new(AT_ONCE)),
            started: AtomicU32::new(0),
        }
    }
}

/// Declaration of `subagent`; the agent runs it itself.
pub(crate) struct Subagent;

impl Tool for Subagent {
    fn def(&self) -> ToolDef {
        ToolDef {
            name: SUBAGENT.into(),
            description: "Run a copy of yourself on a task: same model, none of this \
                          conversation, so put all it needs in `task`. Calls made in one \
                          message run at once (4 at most). Prefer reading and searching; if \
                          they write, give each its own files. With `wait`: false, you get a \
                          ticket at once; the answer comes later, in this turn or at the start \
                          of your next one."
                .into(),
            schema: json!({
                "type": "object",
                "properties": {"task": {"type": "string"}, "wait": {"type": "boolean"}},
                "required": ["task"],
            }),
        }
    }

    fn access(&self, _: &Value, _: &Context) -> Result<Access, String> {
        Ok(Access::Talk(SUBAGENT.into()))
    }

    fn run(&self, _: Call, _: Context) -> BoxFuture<'static, Result<String, String>> {
        async { Err("subagent is run by the agent".into()) }.boxed()
    }
}

impl Agent {
    /// A copy with nothing of the conversation and no more rights than this
    /// bot has at this moment: its policy, folder and tools, not a new reading
    /// of the configuration.
    pub(crate) fn copy(&self, team: &Team) -> Result<Agent, String> {
        // A provider of its own, as two at once must not share one.
        let provider = veloce_i18n::in_english(|| {
            team.config()
                .and_then(|config| (team.providers)(&config, &self.bot.provider))
                .map_err(|e| e.to_string())
        })?;
        let mut bot = self.bot.clone();
        bot.can_create_bots = false;
        bot.reflect_every = Some(0);
        let mut copy = Agent::new(bot, "", provider);
        let own = self.own_system.unwrap_or(self.system.len());
        copy.system = format!("{}{ROLE}", &self.system[..own]);
        copy.turn_reasoning = self.turn_reasoning;
        copy.guard = self.guard.clone();
        copy.tools = self
            .tools
            .iter()
            .filter(|t| TOOLS.contains(&t.def().name.as_str()))
            .cloned()
            .collect();
        copy.ledger = self.ledger.clone();
        copy.pricing = self.pricing.clone();
        copy.limits = self.limits.clone();
        copy.attachments = self.attachments.clone();
        // The judge goes by what the human asked, not by the words of a model.
        copy.copy_of = Some(self.request());
        Ok(copy)
    }

    /// Gives `other`, about to work for this turn, what the turn shares.
    pub(crate) fn lend(&self, other: &mut Agent, checkpoint: &str) {
        // The same point for `undo`.
        other.checkpoint = Some(checkpoint.to_owned());
        other.issued = self.issued.clone();
        other.turn_spent = self.turn_spent.clone();
        other.goal_meter = self.goal_meter.clone();
        other.max_steps = self.max_steps;
        other.crew = self.crew.clone();
        // The mode is lent: whoever is called on works in plan mode too, and
        // follows a change of the mode as the bot does. It is the same flag
        // that the human changes: an `ask` with `wait: false` that is still
        // running when the human approves the plan is no longer in plan mode
        // from its next step, and may then write with its own rights. The
        // plan itself (`plan_slot`) is not lent: only the bot of the
        // conversation proposes, reports, or is told of it.
        other.plan = self.plan.clone();
        // Copilot mode is lent the same way.
        other.copilot = self.copilot.clone();
        other.origin = Origin {
            caller: Some(self.bot.name.clone()),
            ..self.origin.clone()
        };
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn subagent(
        &self,
        id: u64,
        call: &ToolCall,
        checkpoint: &str,
        events: &mpsc::Sender<Event>,
        desk: &Desk,
    ) -> Result<String, String> {
        let team = self.spawn.as_ref().ok_or("subagent is not available")?;
        let task = call.arguments["task"]
            .as_str()
            .filter(|t| !t.trim().is_empty())
            .ok_or("argument `task` (text) required")?;
        let wait = match call.arguments.get("wait") {
            None => true,
            Some(Value::Bool(wait)) => *wait,
            Some(_) => return Err("argument `wait` must be true or false".into()),
        };
        let mut copy = self.copy(team)?;
        self.lend(&mut copy, checkpoint);
        let number = self.crew.started.fetch_add(1, Ordering::Relaxed) + 1;
        // `#` is in no bot name: interfaces tell a copy by it.
        let name = format!("{}#{number}", self.bot.name);
        let input = task.to_owned();
        let tally = self.tally.clone();
        let slots = self.crew.slots.clone();
        let bot = name.clone();
        let call_id = call.id.clone();
        let build = move |events: mpsc::Sender<Event>, desk: Desk| {
            Consultation {
                agent: copy,
                memory: None,
                input,
                id,
                call_id,
                bot,
                events,
                desk,
                asking: tally,
                place: None,
                slot: Some(slots),
            }
            .run()
        };
        self.hand_over(id, call, name, "subagent", task, wait, build, events, desk)
            .await
    }

    /// Waits for a consultation, or lets it work on and gives a ticket. `line`:
    /// the conversation of the bot called, or the number of a copy.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn hand_over(
        &self,
        id: u64,
        call: &ToolCall,
        line: String,
        kind: &'static str,
        input: &str,
        wait: bool,
        build: impl FnOnce(mpsc::Sender<Event>, Desk) -> BoxFuture<'static, Result<String, String>>
        + Send
        + 'static,
        events: &mpsc::Sender<Event>,
        desk: &Desk,
    ) -> Result<String, String> {
        if wait {
            return build(events.clone(), desk.clone()).await;
        }
        let (name, thread) = split_line(&line);
        let told = match thread {
            Some(thread) => format!("{name} (thread {thread})"),
            None => name.to_owned(),
        };
        // A server that keeps the registry: the ticket outlives the turn, and
        // any turn of the conversation can read or stop it.
        if let Some((tasks, conversation)) = self.durable() {
            let info = tasks.insert(conversation, &self.bot.name, &line, kind, input)?;
            let ticket = tasks.spawn_durable(&info, Some(id), call.id.clone(), build)?;
            let sent = Event::AskSent {
                id,
                call_id: call.id.clone(),
                ticket,
                bot: name.to_owned(),
                command: None,
            };
            let _ = events.send(sent).await;
            return Ok(format!(
                "#{ticket} sent to {told}; its answer will come to you, do not wait or ask again"
            ));
        }
        // No registry, or a bot called on: the ticket belongs to the turn,
        // which ends once the answer has come. Numbered by the registry, if
        // any, not to share a number with a durable ticket.
        let asks = &self.state.asks;
        let ticket = asks.ticket(self.tasks.as_deref())?;
        let sent = Event::AskSent {
            id,
            call_id: call.id.clone(),
            ticket,
            bot: name.to_owned(),
            command: None,
        };
        let _ = events.send(sent).await;
        let source = crate::later::Source::Bot(name.to_owned());
        asks.launch(
            build(events.clone(), desk.clone()),
            call.id.clone(),
            ticket,
            source,
        )?;
        Ok(format!(
            "#{ticket} sent to {told}; its answer will come to you, do not wait or ask again"
        ))
    }

    /// The slots that limit how many copies run at once, for a restarted one.
    pub(crate) fn crew_slots(&self) -> Arc<Semaphore> {
        self.crew.slots.clone()
    }
}

#[cfg(test)]
mod tests {
    use crate::team::{Link, tests::team_with_servers};

    #[test]
    fn a_copy_has_at_most_the_servers_of_its_parent() {
        let team = team_with_servers("copy");
        let parent = team.build("a", &Link::default(), None, 0).unwrap();
        assert_eq!(parent.copy(&team).unwrap().bot.mcp, ["x", "y"]);
        let mut fewer = parent;
        fewer.bot.mcp = vec!["y".into()];
        assert_eq!(fewer.copy(&team).unwrap().bot.mcp, ["y"]);
    }
}
