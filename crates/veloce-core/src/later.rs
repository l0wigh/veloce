//! What a turn does not wait for: other bots and shell commands. And the call
//! on another bot, waited for or not.
//!
//! What runs in the background belongs to the turn that asked: it is polled
//! along with the turn and dropped with it, never spawned. Stopping a turn so
//! stops all of it at once, and frees the memory of the bots called on.
//!
//! Except under a server that keeps the registry of tickets (`tasks.rs`):
//! there an `ask` or a `subagent` not waited for is a durable ticket, spawned,
//! which outlives the turn. Commands stay with their turn, and so does what a
//! bot called on asks: its answers are for it, not for the conversation.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::convert::Infallible;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use futures::StreamExt;
use futures::future::{AbortHandle, Abortable, BoxFuture, FutureExt, Shared};
use futures::stream::FuturesUnordered;
use serde_json::{Value, json};
use tokio::sync::{Semaphore, mpsc, oneshot};
use veloce_memory::Store;
use veloce_policy::Access;
use veloce_proto::{ContentPart, Event, ToolDef};
use veloce_tools::{Call, Context, Monitor, Tool};

use crate::agent::{Agent, Desk, Tally, add_usage};
use crate::tasks::TaskStore;

/// Over once a call to a bot, and those made to it before, are over.
type Over = Shared<BoxFuture<'static, ()>>;

/// The rank of a call among those made to one conversation of a bot: two at
/// once would not share its memory. Freed when dropped.
pub(crate) struct Place {
    before: Option<Over>,
    _released: oneshot::Sender<()>,
}

/// The order of the calls made to each conversation of a bot called on.
#[derive(Default)]
pub(crate) struct Ranks {
    /// The last call, by [`line_key`](veloce_memory::line_key).
    last: Mutex<HashMap<String, Over>>,
}

impl Ranks {
    /// Taken in the order the model made the calls, before any of them runs.
    pub fn place(&self, line: &str) -> Place {
        let (released, over) = oneshot::channel::<()>();
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        // Those over have nobody to hold back: the map does not grow with them.
        last.retain(|_, call| call.clone().now_or_never().is_none());
        let before = last.get(line).cloned();
        let earlier = before.clone();
        let mine = async move {
            if let Some(earlier) = earlier {
                earlier.await;
            }
            // Never sent: dropping the place is what frees it.
            let _ = over.await;
        };
        last.insert(line.to_owned(), mine.boxed().shared());
        Place {
            before,
            _released: released,
        }
    }
}

type Task = BoxFuture<'static, ()>;

/// Tool to read or stop a command running in the background.
pub(crate) const JOB: &str = "job";
/// Lines of each output that `job` shows.
const TAIL: usize = 30;

/// Only its definition: what it does is the business of the turn.
pub(crate) struct Job;

impl Tool for Job {
    fn def(&self) -> ToolDef {
        ToolDef {
            name: JOB.into(),
            description: "Look at one of your background commands or asks (`ticket`), or at a \
                          `keep` process of this project (`process`, such as \"p3\"): its last \
                          lines and how long it has run, or whether the bot still works; with \
                          `stop`, end it."
                .into(),
            schema: json!({
                "type": "object",
                "properties": {
                    "ticket": {"type": "integer"},
                    "process": {"type": "string"},
                    "stop": {"type": "boolean"},
                },
            }),
        }
    }

    fn access(&self, _: &Value, _: &Context) -> Result<Access, String> {
        Ok(Access::Talk(String::new()))
    }

    fn run(&self, _: Call, _: Context) -> BoxFuture<'static, Result<String, String>> {
        async { Err("job is not available".into()) }.boxed()
    }
}

/// What a ticket was given for.
#[derive(Clone)]
pub(crate) enum Source {
    Bot(String),
    Command { line: String, monitor: Monitor },
}

impl Source {
    fn answer(&self, call_id: String, ticket: u32, content: String, is_error: bool) -> ContentPart {
        let (bot, command) = match self {
            Source::Bot(bot) => (bot.clone(), None),
            Source::Command { line, .. } => (String::new(), Some(line.clone())),
        };
        ContentPart::Answer {
            call_id,
            ticket,
            bot,
            content: veloce_tools::truncate(content),
            is_error,
            command,
        }
    }
}

/// A bot called in the background: its name, what cuts its work short, and
/// whether the work is over.
type Called = (String, AbortHandle, Arc<AtomicBool>);

/// The background asks and commands of one turn.
pub(crate) struct Asks {
    launch: Option<mpsc::UnboundedSender<Task>>,
    answers: (
        mpsc::UnboundedSender<ContentPart>,
        mpsc::UnboundedReceiver<ContentPart>,
    ),
    /// Answers received, not yet in the history.
    pub ready: VecDeque<ContentPart>,
    sent: AtomicU32,
    pub delivered: u32,
    /// Launched, and whose answer has not come: ticket, call, source.
    open: Mutex<Vec<(u32, String, Source)>>,
    /// Every command of the turn, over or not, by ticket.
    jobs: Mutex<BTreeMap<u32, (String, Monitor)>>,
    /// Every bot called in the background this turn, by ticket: its name, and
    /// what cuts its work short.
    bots: Mutex<BTreeMap<u32, Called>>,
    /// Of the calls of this turn, when no registry keeps those of the
    /// conversation.
    ranks: Ranks,
}

impl Default for Asks {
    fn default() -> Self {
        Self {
            launch: None,
            answers: mpsc::unbounded_channel(),
            ready: VecDeque::new(),
            sent: AtomicU32::new(0),
            delivered: 0,
            open: Mutex::default(),
            jobs: Mutex::default(),
            bots: Mutex::default(),
            ranks: Ranks::default(),
        }
    }
}

impl Asks {
    /// The rank of a call among those of this turn.
    pub fn place(&self, line: &str) -> Place {
        self.ranks.place(line)
    }

    /// Gives what runs the background tasks of a turn: poll it with the turn.
    pub fn start(&mut self) -> impl Future<Output = Infallible> + Send + use<> {
        let (launch, launched) = mpsc::unbounded_channel();
        self.launch = Some(launch);
        run(launched)
    }

    /// The number of a new background task, counted among those sent. When a
    /// registry of durable tickets exists, the number is drawn from it: a
    /// ticket of the turn then never shares one with a durable ticket.
    pub fn ticket(&self, tasks: Option<&TaskStore>) -> Result<u32, String> {
        match tasks {
            Some(tasks) => {
                let number = u32::try_from(tasks.next_ticket())
                    .map_err(|_| "ticket number too large".to_owned())?;
                self.sent.fetch_add(1, Ordering::Relaxed);
                Ok(number)
            }
            None => Ok(self.sent.fetch_add(1, Ordering::Relaxed) + 1),
        }
    }

    /// Whether some answers are still to be given to the model.
    pub fn unanswered(&self) -> bool {
        self.sent.load(Ordering::Relaxed) > self.delivered
    }

    /// Runs `work` in the background: its outcome becomes the answer to
    /// `ticket`.
    pub fn launch(
        &self,
        work: BoxFuture<'static, Result<String, String>>,
        call_id: String,
        ticket: u32,
        source: Source,
    ) -> Result<(), String> {
        let answers = self.answers.0.clone();
        let asked = (ticket, call_id.clone(), source.clone());
        if let Source::Command { line, monitor } = &source {
            let mut jobs = self.jobs.lock().unwrap_or_else(PoisonError::into_inner);
            jobs.insert(ticket, (line.clone(), monitor.clone()));
        }
        let work: BoxFuture<'static, Result<String, String>> = if let Source::Bot(bot) = &source {
            // Dropped when stopped: as with the human's Stop, nothing the bot
            // was doing is recorded.
            let (handle, registration) = AbortHandle::new_pair();
            let mut bots = self.bots.lock().unwrap_or_else(PoisonError::into_inner);
            let over = Arc::new(AtomicBool::new(false));
            bots.insert(ticket, (bot.clone(), handle, over.clone()));
            Abortable::new(work, registration)
                .map(move |r| {
                    over.store(true, Ordering::Relaxed);
                    r.unwrap_or_else(|_| Err("stopped on request".into()))
                })
                .boxed()
        } else {
            work
        };
        let task = async move {
            let outcome = work.await;
            let is_error = outcome.is_err();
            let content = outcome.unwrap_or_else(|e| e);
            // The turn may be over: then nobody reads it.
            let _ = answers.send(source.answer(call_id, ticket, content, is_error));
        };
        let launch = self.launch.as_ref().ok_or("no background here")?;
        let _ = launch.send(task.boxed());
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        open.push(asked);
        Ok(())
    }

    /// What `job` answers. Only the commands of this turn are known:
    /// `None` if the ticket is not of this turn.
    pub fn job(&self, ticket: u32, stop: bool) -> Result<Option<String>, String> {
        let jobs = self.jobs.lock().unwrap_or_else(PoisonError::into_inner);
        let Some((line, monitor)) = jobs.get(&ticket) else {
            return self.bot_job(ticket, stop);
        };
        let ran = monitor.elapsed().as_secs();
        if monitor.is_over() {
            return Ok(Some(format!(
                "#{ticket} is over after {ran} s; its result comes to you on its own"
            )));
        }
        if stop {
            monitor.stop();
            return Ok(Some(format!(
                "#{ticket} is being stopped; its output will come to you as its result"
            )));
        }
        let tail = monitor.tail(TAIL);
        Ok(Some(format!(
            "#{ticket} running for {ran} s: {line}\n{tail}"
        )))
    }

    /// `job` on the ticket of a bot called in the background.
    fn bot_job(&self, ticket: u32, stop: bool) -> Result<Option<String>, String> {
        let bots = self.bots.lock().unwrap_or_else(PoisonError::into_inner);
        let Some((bot, handle, over)) = bots.get(&ticket) else {
            return Ok(None);
        };
        let open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        if over.load(Ordering::Relaxed) || !open.iter().any(|(t, ..)| *t == ticket) {
            return Err(format!("#{ticket} ({bot}) is already over"));
        }
        if !stop {
            return Ok(Some(format!("#{ticket}: {bot} is still working")));
        }
        handle.abort();
        Ok(Some(format!(
            "#{ticket}: {bot} is stopped; its answer will be \"stopped on request\""
        )))
    }

    /// Takes the answers that have come.
    pub fn collect(&mut self) {
        while let Ok(answer) = self.answers.1.try_recv() {
            self.receive(answer);
        }
    }

    fn receive(&mut self, answer: ContentPart) {
        if let ContentPart::Answer { ticket, .. } = &answer {
            let open = self.open.get_mut().unwrap_or_else(PoisonError::into_inner);
            // Only what this turn launched counts towards `unanswered`: the
            // answer of a durable ticket is delivered without being waited for.
            if open.iter().any(|(t, ..)| *t == *ticket) {
                self.delivered += 1;
            }
            open.retain(|(t, ..)| t != ticket);
        }
        self.ready.push_back(answer);
    }

    /// Where the answers of this turn's background work go.
    pub fn answer_sink(&self) -> mpsc::UnboundedSender<ContentPart> {
        self.answers.0.clone()
    }

    /// The turn is over: the answers not given to the model yet, in ticket
    /// order. What is still at work gets one saying it was stopped, so that no
    /// ticket waits forever.
    pub fn close(&mut self) -> Vec<ContentPart> {
        self.collect();
        let open = self.open.get_mut().unwrap_or_else(PoisonError::into_inner);
        let stopped = open.drain(..).map(|(ticket, call_id, source)| {
            let content = match &source {
                Source::Bot(_) => "stopped before answering".into(),
                Source::Command { monitor, .. } => format!(
                    "stopped before its end, after {} s\n{}",
                    monitor.elapsed().as_secs(),
                    monitor.output()
                ),
            };
            source.answer(call_id, ticket, content, true)
        });
        let mut late: Vec<ContentPart> = self.ready.drain(..).chain(stopped).collect();
        late.sort_by_key(|part| match part {
            ContentPart::Answer { ticket, .. } => *ticket,
            _ => 0,
        });
        late
    }

    /// Waits for the next answer. Cancel safe.
    pub async fn next(&mut self) {
        if let Some(answer) = self.answers.1.recv().await {
            self.receive(answer);
        }
    }
}

async fn run(mut launched: mpsc::UnboundedReceiver<Task>) -> Infallible {
    let mut running = FuturesUnordered::new();
    loop {
        tokio::select! {
            Some(task) = launched.recv() => running.push(task),
            Some(()) = running.next() => {}
            else => std::future::pending::<()>().await,
        }
    }
}

/// A bot called on. What it spent counts for the asking turn, even if it is
/// stopped before its end.
struct Consulted {
    agent: Agent,
    asking: Arc<Mutex<Tally>>,
}

impl Drop for Consulted {
    fn drop(&mut self) {
        let spent = self.agent.tally().spent;
        let mut asking = self.asking.lock().unwrap_or_else(PoisonError::into_inner);
        asking.spent.add(spent);
    }
}

/// One call to a bot, ready to run. It owns all it needs.
pub(crate) struct Consultation {
    pub agent: Agent,
    /// Where the bot keeps what it was asked in this conversation.
    pub memory: Option<(Arc<Store>, String)>,
    pub input: String,
    pub id: u64,
    pub call_id: String,
    pub bot: String,
    pub events: mpsc::Sender<Event>,
    pub desk: Desk,
    pub asking: Arc<Mutex<Tally>>,
    pub place: Option<Place>,
    /// Waited for before starting, and held until the end: how many subagents
    /// run at once.
    pub slot: Option<Arc<Semaphore>>,
}

impl Consultation {
    /// What the bot does is shown to the interface, and its permission requests
    /// reach the human. `BoxFuture`: recursive.
    pub fn run(self) -> BoxFuture<'static, Result<String, String>> {
        async move {
            let Consultation {
                agent,
                memory,
                input,
                id,
                call_id,
                bot,
                events,
                desk,
                asking,
                mut place,
                slot,
            } = self;
            if let Some(before) = place.as_mut().and_then(|p| p.before.take()) {
                before.await;
            }
            // Never closed. Given back however this future ends, dropped too.
            let _slot = match slot {
                Some(slots) => slots.acquire_owned().await.ok(),
                None => None,
            };
            // Declared after `place`: its memory is free before its rank is.
            let mut other = Consulted { agent, asking };
            // It remembers the earlier requests of this conversation.
            if let Some((store, key)) = memory {
                // Never without its memory and silent about it.
                (other.agent.attach(store, key))
                    .map_err(|e| format!("the conversation with {bot} cannot be opened: {e}"))?;
            }
            other.agent.begin(input, &[]);

            let (sender, mut receiver) = mpsc::channel::<Event>(64);
            let wrap = |event| Event::Delegated {
                id,
                call_id: Some(call_id.clone()),
                bot: bot.clone(),
                event: Box::new(event),
            };
            // A subagent goes by its number, not by the name of the bot.
            let label = |event| match event {
                Event::MessageStart { id, .. } => Event::MessageStart {
                    id,
                    bot: bot.clone(),
                },
                event => event,
            };
            let end = {
                let turn = other.agent.respond(id, &sender, desk, None);
                tokio::pin!(turn);
                loop {
                    tokio::select! {
                        biased;
                        Some(event) = receiver.recv() => {
                            let _ = events.send(wrap(label(event))).await;
                        }
                        end = &mut turn => break end,
                    }
                }
            };
            while let Ok(event) = receiver.try_recv() {
                let _ = events.send(wrap(label(event))).await;
            }
            let outcome = other.agent.finish();
            for event in outcome.answered {
                let _ = events.send(wrap(event)).await;
            }
            let _ = events.send(wrap(end.clone())).await;
            match end {
                Event::MessageEnd { usage, .. } => {
                    let mut asking = other.asking.lock().unwrap_or_else(PoisonError::into_inner);
                    add_usage(&mut asking.delegated, usage);
                    Ok(outcome.text)
                }
                Event::Error { message } => Err(message),
                _ => Err("no answer".into()),
            }
        }
        .boxed()
    }
}
