//! A conversation with a bot, driven by the protocol.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use tokio::sync::{Notify, mpsc};
use veloce_memory::chat_key;
use veloce_policy::Policy;
use veloce_proto::{BotSpec, Command, Conversation, Effort, Event};
use veloce_providers::Provider;
use veloce_tools::{Context, Tool};

use crate::agent::Agent;
use crate::config::{self, ConfigError};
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
}

impl Incoming {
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
            }),
            _ => None,
        }
    }

    /// Several messages as one: the texts apart, all the files, and the level
    /// of the last one.
    fn merged(messages: Vec<Self>) -> Option<Self> {
        let reasoning = messages.last()?.reasoning;
        let (texts, files): (Vec<_>, Vec<_>) = messages
            .into_iter()
            .map(|m| (m.text, m.attachments))
            .unzip();
        let texts: Vec<String> = texts.into_iter().filter(|t| !t.is_empty()).collect();
        Some(Self {
            text: texts.join("\n\n"),
            reasoning,
            attachments: files.concat(),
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
    let turn = agent.respond(id, events, desk, inbox);
    tokio::pin!(turn);
    loop {
        tokio::select! {
            // What was received is known to the turn before it goes on.
            biased;
            command = commands.recv() => match command? {
                Command::Cancel => return Some(Event::Cancelled { id }),
                Command::Permission { call_id, allow } => {
                    let _ = permission_tx.send((call_id, allow));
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
        if let Some(store) = &team.store {
            agent.plan_slot = Some(crate::plan::Slot::new(store.clone(), conversation.id));
            agent
                .attach(store.clone(), chat_key(conversation.id))
                .map_err(|e| {
                    crate::config::attach_error(e, ConfigError::ConversationBusy(conversation.id))
                })?;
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

    pub(crate) fn marks(&self) -> Marks {
        self.marks.clone()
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
        loop {
            let message = match next.take() {
                Some(message) => message,
                None => match commands.recv().await {
                    // `Cancel` and `Permission` outside a turn are meaningless.
                    Some(command) => match Incoming::from(command) {
                        Some(message) => message,
                        None => continue,
                    },
                    None => return,
                },
            };

            let id = self.next_id;
            self.next_id += 1;
            self.refresh();
            self.agent.turn_reasoning = message.reasoning;
            // Before anything of this turn can be stored or sent.
            self.marks
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push_back(self.agent.stored());
            self.agent.begin(message.text, &message.attachments);
            let pending = Pending::Inbox(&inbox);
            let Some(end) = drive(&mut self.agent, id, &mut commands, &events, pending).await
            else {
                return;
            };
            // A partial answer stays in the history; a turn with nothing leaves it.
            let outcome = self.agent.finish();
            for answered in outcome.answered {
                let _ = events.send(answered).await;
            }
            if let Some(message) = outcome.warning {
                let _ = events.send(Event::Warning { message }).await;
            }
            // Sent before the end of the turn, not read yet.
            while let Ok(command) = commands.try_recv() {
                inbox.push(command);
            }
            if events.send(end).await.is_err() {
                return;
            }
            let waiting = inbox.take();
            if waiting.len() > 1 {
                let merged = Event::Absorbed {
                    id: self.next_id,
                    count: waiting.len() - 1,
                };
                let _ = events.send(merged).await;
            }
            next = Incoming::merged(waiting);
        }
    }
}
