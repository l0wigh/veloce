//! A conversation with a bot, driven by the protocol.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use tokio::sync::{Notify, mpsc};
use veloce_memory::chat_key;
use veloce_policy::Policy;
use veloce_proto::{BotSpec, Command, Conversation, Effort, Event, Nudge};
use veloce_providers::Provider;
use veloce_tools::{Context, Tool};

use crate::agent::Agent;
use crate::config::{self, ConfigError};
use crate::goal;
use crate::team::Team;

/// For each turn whose end the hub has not seen, oldest first: the id of the
/// last message stored before it. What is stored after it, that turn or a later
/// one wrote.
pub(crate) type Marks = Arc<Mutex<VecDeque<i64>>>;

pub struct Session {
    agent: Agent,
    /// Kept for who reads the history while turns run.
    marks: Marks,
    /// Source for hot reloading.
    team: Option<(Team, String)>,
    /// `(provider, model)` of the conversation, over the bot's.
    model: Option<(String, String)>,
    next_id: u64,
    /// Keys the provider of the agent was built with.
    keys: u64,
}

/// Interface side of the in-process transport. Closing `commands` stops the session.
pub struct Handle {
    pub commands: mpsc::Sender<Command>,
    pub events: mpsc::Receiver<Event>,
}

impl Handle {
    pub(crate) fn pair() -> (Self, mpsc::Receiver<Command>, mpsc::Sender<Event>) {
        let (commands, command_rx) = mpsc::channel(16);
        let (event_tx, events) = mpsc::channel(256);
        (Self { commands, events }, command_rx, event_tx)
    }
}

/// A message received from the interface.
pub(crate) struct Incoming {
    pub text: String,
    reasoning: Option<Effort>,
    pub attachments: Vec<String>,
    /// Replies to a series of `ask_user`: `text` is what the model reads of them.
    replies: Option<(String, Vec<veloce_proto::Reply>)>,
    /// The line of a goal, which is the whole message.
    nudge: Option<Nudge>,
    /// Said out loud.
    pub spoken: bool,
}

impl Incoming {
    /// The turn of a goal that the server starts by itself.
    fn nudged(nudge: Nudge, reasoning: Option<Effort>) -> Self {
        Self {
            text: String::new(),
            reasoning,
            attachments: Vec::new(),
            replies: None,
            nudge: Some(nudge),
            spoken: false,
        }
    }

    fn from(command: Command) -> Option<Self> {
        match command {
            Command::SendMessage {
                text,
                reasoning,
                attachments,
            } => Some(Self {
                text,
                reasoning,
                attachments,
                replies: None,
                nudge: None,
                spoken: false,
            }),
            Command::Spoken {
                text,
                reasoning,
                attachments,
            } => Some(Self {
                text,
                reasoning,
                attachments,
                replies: None,
                nudge: None,
                spoken: true,
            }),
            Command::Replies {
                call_id,
                replies,
                text,
                reasoning,
            } => Some(Self {
                text,
                reasoning,
                attachments: Vec::new(),
                replies: Some((call_id, replies)),
                nudge: None,
                spoken: false,
            }),
            _ => None,
        }
    }

    /// Several messages as one: the texts apart, all the files, and the level
    /// of the last one.
    fn merged(mut messages: Vec<Self>) -> Option<Self> {
        let reasoning = messages.last()?.reasoning;
        // Replies are only ever sent to an idle conversation, so they come
        // first: they stay a message of their own.
        let replies = messages.iter_mut().find_map(|m| m.replies.take());
        let spoken = messages.iter().any(|m| m.spoken);
        let (texts, files): (Vec<_>, Vec<_>) = messages
            .into_iter()
            .map(|m| (m.text, m.attachments))
            .unzip();
        let texts: Vec<String> = texts.into_iter().filter(|t| !t.is_empty()).collect();
        Some(Self {
            text: texts.join("\n\n"),
            reasoning,
            attachments: files.concat(),
            replies,
            nudge: None,
            spoken,
        })
    }
}

/// Messages sent during a turn: the turn reads them between two tool steps,
/// and what it leaves makes the next one.
#[derive(Default)]
pub(crate) struct Inbox {
    messages: Mutex<Vec<Incoming>>,
    /// Keeps a wake up for a turn that was not yet waiting.
    pushed: Notify,
}

impl Inbox {
    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<Incoming>> {
        self.messages.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Ends once a message has been pushed, maybe before the call.
    pub(crate) async fn arrived(&self) {
        self.pushed.notified().await;
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.lock().is_empty()
    }

    pub(crate) fn take(&self) -> Vec<Incoming> {
        std::mem::take(&mut *self.lock())
    }

    /// Ignores anything but a message.
    fn push(&self, command: Command) {
        if let Some(message) = Incoming::from(command) {
            self.lock().push(message);
            self.pushed.notify_one();
        }
    }
}

/// Where the messages received during a turn go.
pub(crate) enum Pending<'a> {
    /// Left to the caller: the turn does not see them.
    Queue(&'a mut VecDeque<Command>),
    /// Read by the running turn.
    Inbox(&'a Inbox),
}

/// Runs a turn while listening to commands. `None` if the interface is gone;
/// messages received during the turn go to `pending`.
pub(crate) async fn drive(
    agent: &mut Agent,
    id: u64,
    commands: &mut mpsc::Receiver<Command>,
    events: &mpsc::Sender<Event>,
    mut pending: Pending<'_>,
) -> Option<Event> {
    let (permission_tx, permission_rx) = mpsc::unbounded_channel();
    let inbox = match &pending {
        Pending::Inbox(inbox) => Some(*inbox),
        Pending::Queue(_) => None,
    };
    let desk = Arc::new(tokio::sync::Mutex::new(permission_rx));
    // Read before the turn borrows the agent: a background ticket's
    // permission request is answered here too.
    let tasks = agent.durable().map(|(tasks, id)| tasks.conversation(id));
    let turn = agent.respond(id, events, desk, inbox);
    tokio::pin!(turn);
    loop {
        tokio::select! {
            // What was received is known to the turn before it goes on.
            biased;
            command = commands.recv() => match command? {
                Command::Cancel => return Some(Event::Cancelled { id }),
                Command::Permission { call_id, allow } => {
                    let routed = tasks
                        .as_ref()
                        .is_some_and(|t| t.answer(&call_id, allow));
                    if !routed {
                        let _ = permission_tx.send((call_id, allow));
                    }
                }
                other => match &mut pending {
                    Pending::Queue(queued) => queued.push_back(other),
                    Pending::Inbox(inbox) => inbox.push(other),
                },
            },
            end = &mut turn => return Some(end),
        }
    }
}

impl Session {
    pub fn new(bot: BotSpec, persona: &str, provider: Arc<dyn Provider>) -> Self {
        Self::from_agent(Agent::new(bot, persona, provider))
    }

    pub fn from_agent(agent: Agent) -> Self {
        Self {
            agent,
            marks: Marks::default(),
            team: None,
            model: None,
            next_id: 1,
            keys: config::secrets_revision(),
        }
    }

    /// Session whose bot follows configuration changes.
    /// With an open database, resumes the latest conversation of the bot.
    pub fn from_team(team: Team, name: &str) -> Result<Self, ConfigError> {
        if team.store.is_some() {
            let conversation = team.conversation(name, false)?;
            return Self::resume(team, &conversation);
        }
        let mut session = Self::from_agent(team.agent(name)?);
        session.team = Some((team, name.to_owned()));
        Ok(session)
    }

    /// Resumes a specific conversation. `team.folder` must be its own.
    pub fn resume(team: Team, conversation: &Conversation) -> Result<Self, ConfigError> {
        let name = conversation.bot.clone();
        let model = conversation
            .provider
            .clone()
            .zip(conversation.model.clone());
        let mut agent = team.agent_on(&name, model.as_ref())?;
        agent.attachments = Some(team.attachments.clone());
        agent.plan.store(conversation.plan, Ordering::SeqCst);
        agent.copilot.store(conversation.copilot, Ordering::SeqCst);
        if let Some(store) = &team.store {
            agent.plan_slot = Some(crate::plan::Slot::new(store.clone(), conversation.id));
            agent.goal_slot = Some(goal::Slot::new(store.clone(), conversation.id));
            agent
                .attach(store.clone(), chat_key(conversation.id))
                .map_err(|e| {
                    crate::config::attach_error(e, ConfigError::ConversationBusy(conversation.id))
                })?;
        }
        if let Some(tasks) = &team.tasks {
            agent.left = tasks.conversation(conversation.id).left.clone();
        }
        let mut session = Self::from_agent(agent);
        session.team = Some((team, name));
        session.model = model;
        Ok(session)
    }

    /// Messages resumed from a previous conversation.
    pub fn remembered(&self) -> usize {
        self.agent.remembered()
    }

    /// Plan mode of the agent, for the hub to change between two steps.
    pub(crate) fn plan(&self) -> Arc<AtomicBool> {
        self.agent.plan.clone()
    }

    /// Copilot mode of the agent, for the same.
    pub(crate) fn copilot(&self) -> Arc<AtomicBool> {
        self.agent.copilot.clone()
    }

    /// The line of the turn that resumes a goal, if one runs.
    fn resumed(&self) -> Option<Nudge> {
        let goal = self.agent.goal_slot.as_ref()?.running()?;
        Some(goal::nudge(&goal, None))
    }

    /// Whether the goal was waiting for background work when the conversation
    /// was closed (its model or its folder changed): the wait goes on. Only
    /// where the tickets are kept: elsewhere, nobody told that it runs.
    fn was_waiting(&self) -> bool {
        self.agent.durable().is_some()
            && (self.agent.goal_slot.as_ref())
                .and_then(goal::Slot::running)
                .is_some_and(|goal| goal.waiting)
    }

    /// Whether background work is still to answer in this conversation.
    fn busy(&self) -> bool {
        self.agent
            .durable()
            .is_some_and(|(tasks, id)| tasks.busy(id))
    }

    /// Ends once the work a goal waits for has answered, or if none is left to.
    async fn answered(&self) {
        if let Some((tasks, id)) = self.agent.durable() {
            tasks.conversation(id).answered().await;
        }
    }

    pub(crate) fn marks(&self) -> Marks {
        self.marks.clone()
    }

    /// Stops the goal that waits, and tells it; `false` if nobody listens.
    async fn stop_waiting(&self, events: &mpsc::Sender<Event>) -> bool {
        match self.agent.goal_slot.as_ref().and_then(goal::stop_waiting) {
            Some(goal) => events.send(Event::Goal { goal: Some(goal) }).await.is_ok(),
            None => true,
        }
    }

    fn refresh(&mut self) {
        // A momentarily invalid definition leaves the bot as is.
        // A new key needs a new provider.
        let keys = config::secrets_revision();
        let fresh = self
            .team
            .as_ref()
            .map(|(team, name)| team.agent_on(name, self.model.as_ref()));
        if let Some(Ok(fresh)) = fresh {
            if self.keys == keys && self.agent.same_setup(&fresh) {
                self.agent.guard = fresh.guard;
                self.agent.pricing = fresh.pricing;
                // Same prompt, but its pinned memories may have other ids.
                self.agent.memory = fresh.memory;
            } else {
                self.agent.reload(fresh);
                self.keys = keys;
            }
        }
    }

    pub fn with_tools(
        mut self,
        tools: Vec<Arc<dyn Tool>>,
        policy: Policy,
        context: Context,
    ) -> Self {
        self.agent = self.agent.with_tools(tools, policy, context);
        self
    }

    /// Starts the session on the current tokio runtime.
    pub fn spawn(self) -> Handle {
        let (handle, commands, events) = Handle::pair();
        tokio::spawn(self.run(commands, events));
        handle
    }

    async fn run(mut self, mut commands: mpsc::Receiver<Command>, events: mpsc::Sender<Event>) {
        let inbox = Inbox::default();
        // What the last turn did not read, merged.
        let mut next: Option<Incoming> = None;
        // The goal goes on once background work has answered.
        let mut waiting = self.was_waiting();
        loop {
            let message = match next.take() {
                Some(message) => message,
                None => match tokio::select! {
                    // A Stop, a message or the end of the session come first.
                    biased;
                    command = commands.recv() => command,
                    () = self.answered(), if waiting => Some(Command::GoalResume),
                } {
                    Some(Command::GoalResume) => match self.resumed() {
                        Some(nudge) => Incoming::nudged(nudge, self.agent.turn_reasoning),
                        // Stopped meanwhile: the answer is for the next message.
                        None => {
                            waiting = false;
                            continue;
                        }
                    },
                    // No turn to cut, but the goal would start one.
                    Some(Command::Cancel) if waiting => {
                        waiting = false;
                        if !self.stop_waiting(&events).await {
                            return;
                        }
                        continue;
                    }
                    // `Cancel` and `Permission` outside a turn are meaningless.
                    Some(command) => match Incoming::from(command) {
                        Some(message) => message,
                        None => continue,
                    },
                    None => return,
                },
            };

            // Stopped meanwhile (the human, between two turns): nothing starts.
            if message.nudge.is_some()
                && self
                    .agent
                    .goal_slot
                    .as_ref()
                    .is_none_or(|slot| slot.running().is_none())
            {
                continue;
            }
            let by_human = message.nudge.is_none();
            let id = self.next_id;
            self.next_id += 1;
            self.refresh();
            self.agent.turn_reasoning = message.reasoning;
            // Before anything of this turn can be stored or sent.
            self.marks
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push_back(self.agent.stored());
            if let Some(nudge) = &message.nudge {
                let nudged = Event::Nudged {
                    nudge: nudge.clone(),
                };
                if events.send(nudged).await.is_err() {
                    return;
                }
            }
            // What the human wrote; answers to questions are not searched.
            let written = (by_human && message.replies.is_none()).then(|| message.text.clone());
            self.agent.begin_with(
                message.text,
                &message.attachments,
                message.replies,
                message.nudge,
                message.spoken,
            );
            if let Some(text) = written {
                self.agent.recall_memories(&text);
            }
            // A goal does not run in plan mode, nor in copilot mode.
            let held_back =
                self.agent.plan.load(Ordering::SeqCst) || self.agent.copilot.load(Ordering::SeqCst);
            if let (true, Some(slot)) = (by_human && !held_back, &self.agent.goal_slot) {
                goal::heard(slot);
            }
            // A turn under a goal counts, and spends from the goal's cap.
            let goal = self.agent.goal_slot.as_ref().and_then(goal::begin);
            let tasks = self.agent.durable();
            self.agent.goal_meter = goal.as_ref().map(|g| match &tasks {
                Some((tasks, id)) => tasks.conversation(*id).meter(g),
                None => Arc::new(goal::Meter::of(g)),
            });
            if let Some(goal) = &goal {
                let told = Event::Goal {
                    goal: Some(goal.clone()),
                };
                if events.send(told).await.is_err() {
                    return;
                }
            }
            let (started, mut timed_out) = (tokio::time::Instant::now(), false);
            let end = {
                let pending = Pending::Inbox(&inbox);
                let driven = drive(&mut self.agent, id, &mut commands, &events, pending);
                match goal.as_ref().and_then(goal::remaining) {
                    // The time of the goal is over: the turn stops as with Stop.
                    Some(left) => {
                        tokio::pin!(driven);
                        tokio::select! {
                            end = &mut driven => end,
                            () = tokio::time::sleep(left) => {
                                timed_out = true;
                                Some(Event::Cancelled { id })
                            }
                        }
                    }
                    None => driven.await,
                }
            };
            let Some(end) = end else {
                return;
            };
            self.agent.failed |= timed_out;
            // A partial answer stays in the history; a turn with nothing leaves it.
            let outcome = self.agent.finish();
            let mut stopped = false;
            while let Ok(command) = commands.try_recv() {
                stopped |= matches!(command, Command::Cancel);
                inbox.push(command);
            }
            // What the reviewer said does not count what came since: an answer
            // from the background, a message of the human.
            let since = !outcome.answered.is_empty() || !inbox.is_empty();
            for answered in outcome.answered {
                let _ = events.send(answered).await;
            }
            if let Some(message) = outcome.warning {
                let _ = events.send(Event::Warning { message }).await;
            }
            // What follows, for a goal: told before the end of the turn, so that
            // whoever sees the end knows the goal's state.
            let settled = match (&self.agent.goal_slot, &self.agent.goal_meter) {
                (Some(slot), Some(meter)) => {
                    let mut facts = std::mem::take(&mut *goal::Facts::lock(&self.agent.facts));
                    if since && facts.report.is_none() {
                        facts.check = None;
                    }
                    Some(goal::settle(
                        slot,
                        meter,
                        started.elapsed(),
                        &end,
                        &facts,
                        timed_out,
                        // After `finish`: what answers from now on is kept.
                        self.busy(),
                    ))
                }
                _ => None,
            };
            if let Some(goal) = settled.as_ref().and_then(|s| s.goal.clone()) {
                let _ = events.send(Event::Goal { goal: Some(goal) }).await;
            }
            // Sent before the end of the turn, not read yet.
            while let Ok(command) = commands.try_recv() {
                stopped |= matches!(command, Command::Cancel);
                inbox.push(command);
            }
            waiting = settled.as_ref().is_some_and(|s| s.waiting);
            // A message of the human takes the next turn, and the goal goes on
            // after it.
            let follows = settled.and_then(|s| s.nudge);
            let goes_on = waiting || follows.is_some();
            let mut nudge = follows.filter(|_| inbox.is_empty());
            if events.send(end).await.is_err() {
                return;
            }
            // A Stop that came too late for the turn is for the goal.
            if goes_on && stopped {
                (waiting, nudge) = (false, None);
                if !self.stop_waiting(&events).await {
                    return;
                }
            }
            let unread = inbox.take();
            if unread.len() > 1 {
                let merged = Event::Absorbed {
                    id: self.next_id,
                    count: unread.len() - 1,
                };
                let _ = events.send(merged).await;
            }
            next = Incoming::merged(unread);
            if let (None, Some(nudge)) = (&next, nudge) {
                next = Some(Incoming::nudged(nudge, self.agent.turn_reasoning));
            }
        }
    }
}
