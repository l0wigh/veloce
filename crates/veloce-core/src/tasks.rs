//! Durable tickets: an ask or a subagent that outlives the turn which
//! started it. The registry in the database is the source of truth, reloaded
//! when a server opens it; the running tickets are kept here, with what
//! cuts them and where their answers go.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use futures::future::{AbortHandle, Abortable, BoxFuture};
use serde_json::Value;
use tokio::sync::{Notify, broadcast, mpsc};
use veloce_memory::{Store, chat_key};
use veloce_proto::{ContentPart, Event, GoalState, PulsePermission, TaskInfo, TaskState, Trace};

use crate::agent::Left;
use crate::goal::Meter;
use crate::later::Ranks;

use crate::agent::Desk;

/// Without an answer within this delay, a permission request is refused.
pub(crate) const ANSWER_TIMEOUT: Duration = Duration::from_secs(600);

/// A running ticket, and what cuts its work short.
struct Running {
    abort: AbortHandle,
}

/// Something changed among the tickets of a conversation.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Change {
    pub conversation: i64,
    /// An answer came while no turn ran: it is news for the human.
    pub answered: bool,
}

/// The turn of a conversation that receives what its durable tickets say.
pub(crate) struct Active {
    /// The turn, to tell it apart from an earlier one.
    pub id: u64,
    /// Its events, through a queue: a full interface channel must not
    /// block a ticket.
    pub events: mpsc::UnboundedSender<Event>,
    /// Where its background answers go.
    pub answers: mpsc::UnboundedSender<ContentPart>,
}

/// Longest arguments shown with a request, once written as JSON.
const MAX_ARGUMENTS: usize = 100_000;

/// A permission that a durable ticket waits for.
struct Request {
    ticket: i64,
    shown: PulsePermission,
    answer: mpsc::UnboundedSender<(String, bool)>,
}

/// What the durable tickets of one conversation hand over to its turns.
#[derive(Default)]
pub(crate) struct ConversationTasks {
    /// The turn under way, if any.
    active: Mutex<Option<Active>>,
    /// Answers arrived while no turn ran, by ticket number.
    pending: Mutex<BTreeMap<i64, ContentPart>>,
    /// Tickets whose answer is still to be handed over. A stopped one is among
    /// them until its answer says so.
    open: Mutex<HashSet<i64>>,
    /// Told of each answer kept, maybe before anybody waits for one.
    kept: Notify,
    /// Permissions asked and not answered yet, the oldest first.
    requests: Mutex<Vec<Request>>,
    /// Messages of the human that no turn has answered yet.
    pub left: Left,
    /// The order of the calls to other bots, from one turn to the next: a
    /// ticket may outlive the turn that asked.
    pub ranks: Ranks,
    /// What the last goal has spent, and when that goal started: one count for
    /// all its turns, and for the tickets that outlive them.
    meter: Mutex<Option<(u64, Arc<Meter>)>>,
}

impl ConversationTasks {
    pub fn activate(&self, turn: Active) {
        *lock(&self.active) = Some(turn);
    }

    pub fn deactivate(&self, id: u64) {
        let mut active = lock(&self.active);
        if active.as_ref().is_some_and(|turn| turn.id == id) {
            *active = None;
        }
    }

    /// The permission to show first, among those that wait.
    pub fn request(&self) -> Option<PulsePermission> {
        lock(&self.requests).first().map(|r| r.shown.clone())
    }

    /// The calls a ticket waits for a permission about.
    pub fn asked_by(&self, ticket: i64) -> Vec<String> {
        let requests = lock(&self.requests);
        let mine = requests.iter().filter(|r| r.ticket == ticket);
        mine.map(|r| r.shown.call_id.clone()).collect()
    }

    /// Answers the request about `call_id`; `false` if it does not wait.
    pub fn answer(&self, call_id: &str, allow: bool) -> bool {
        let mut requests = lock(&self.requests);
        let Some(at) = requests.iter().position(|r| r.shown.call_id == call_id) else {
            return false;
        };
        let _ = requests.remove(at).answer.send((call_id.to_owned(), allow));
        true
    }

    /// The count of `goal`, the same as long as it is that goal.
    pub fn meter(&self, goal: &GoalState) -> Arc<Meter> {
        let mut kept = lock(&self.meter);
        match kept.as_ref() {
            Some((started, meter)) if *started == goal.started_ms => meter.clone(),
            _ => {
                let meter = Arc::new(Meter::of(goal));
                *kept = Some((goal.started_ms, meter.clone()));
                meter
            }
        }
    }

    /// Whether a ticket is still to answer. Read once the turn is
    /// deactivated, `true` means that its answer will be kept.
    fn busy(&self) -> bool {
        !lock(&self.open).is_empty()
    }

    /// Ends once an answer is kept for the next turn, or no ticket is left to
    /// give one. Looked at before each wait: an answer kept earlier is seen,
    /// and a signal whose answer was read since only makes it look again.
    pub async fn answered(&self) {
        while lock(&self.pending).is_empty() && self.busy() {
            self.kept.notified().await;
        }
    }

    /// Its conversation is deleted, and its number may serve again: nothing
    /// is left to hand over, and nobody waits for an answer.
    fn forget(&self) {
        // As in `deliver`: an answer comes before, or finds its ticket closed.
        let _active = lock(&self.active);
        lock(&self.open).clear();
        lock(&self.pending).clear();
        lock(&self.requests).clear();
        lock(&self.left).clear();
        *lock(&self.meter) = None;
    }

    /// Gives an answer to the turn under way, or keeps it for the next:
    /// `true` if it is kept. That of a ticket forgotten since goes nowhere.
    fn deliver(&self, id: i64, mut answer: ContentPart) -> bool {
        let mut active = lock(&self.active);
        if !lock(&self.open).contains(&id) {
            return false;
        }
        if let Some(turn) = active.as_ref() {
            match turn.answers.send(answer) {
                Ok(()) => {
                    lock(&self.open).remove(&id);
                    return false;
                }
                // The turn is gone: the next one will read it.
                Err(sent) => {
                    answer = sent.0;
                    *active = None;
                }
            }
        }
        // Kept before it is closed: a reader sees one or the other.
        lock(&self.pending).insert(id, answer);
        lock(&self.open).remove(&id);
        self.kept.notify_one();
        true
    }

    /// Keeps again the answers given to a turn that left nothing.
    pub fn give_back(&self, answers: Vec<ContentPart>) {
        let mut pending = lock(&self.pending);
        for answer in answers {
            if let ContentPart::Answer { ticket, .. } = &answer {
                pending.entry(i64::from(*ticket)).or_insert(answer);
            }
        }
        self.kept.notify_one();
    }

    /// The answers arrived while no turn ran, in ticket order.
    pub fn drain(&self) -> Vec<ContentPart> {
        std::mem::take(&mut *lock(&self.pending))
            .into_values()
            .collect()
    }
}

/// The durable tickets, kept in the database of a Veloce directory.
pub struct TaskStore {
    store: Arc<Store>,
    /// The last ticket number given out, whatever runs the ticket: one
    /// numbering space, so a background command of a turn never shares a
    /// number with a durable ticket.
    next: AtomicI64,
    /// The tickets running in this server, and what cuts them.
    running: Mutex<HashMap<i64, Running>>,
    /// What each conversation hands over to its turns.
    conversations: Mutex<HashMap<i64, Arc<ConversationTasks>>>,
    /// The conversations whose tickets changed.
    changes: broadcast::Sender<Change>,
}

impl TaskStore {
    /// Opens the registry. Every ticket still `running` belonged to a server
    /// that is gone: it is written `interrupted`, never replayed. The answers
    /// that no turn had read are kept for the next one again.
    pub fn open(store: Arc<Store>) -> Result<Self, String> {
        store.interrupt_running_tasks()?;
        let mut conversations: HashMap<i64, Arc<ConversationTasks>> = HashMap::new();
        for (id, conversation, answer) in store.kept_answers()? {
            let tasks = conversations.entry(conversation).or_default();
            lock(&tasks.pending).insert(id, answer);
        }
        let next = AtomicI64::new(store.max_task_id()?);
        Ok(Self {
            store,
            next,
            running: Mutex::new(HashMap::new()),
            conversations: Mutex::new(conversations),
            changes: broadcast::channel(256).0,
        })
    }

    /// The tickets of a conversation, the oldest first.
    pub fn list(&self, conversation: i64) -> Result<Vec<TaskInfo>, String> {
        self.store.tasks(conversation)
    }

    /// One ticket, whatever its conversation.
    pub(crate) fn get(&self, id: i64) -> Result<Option<TaskInfo>, String> {
        self.store.task(id)
    }

    /// The input a ticket was given, to replay it.
    pub(crate) fn input(&self, id: i64) -> Result<Option<String>, String> {
        self.store.task_input(id)
    }

    /// Whether an ask or a subagent at work is still to answer in
    /// `conversation`. A `cron` run is not one: it follows a turn of the
    /// conversation, which would wait for itself.
    pub(crate) fn busy(&self, conversation: i64) -> bool {
        self.conversation(conversation).busy()
    }

    /// Whether `text` is the prompt of a cron run under way in `conversation`.
    pub(crate) fn scheduled(&self, conversation: i64, text: &str) -> bool {
        let runs = self.list(conversation).unwrap_or_default();
        runs.iter()
            .filter(|t| t.kind == crate::cron::KIND && t.state == TaskState::Running)
            .filter_map(|t| self.input(t.id).ok().flatten())
            .any(|prompt| prompt.trim() == text.trim())
    }

    /// Writes what the goal of `conversation` has spent, for a ticket that ends
    /// when no turn may follow.
    fn count(&self, conversation: i64) {
        let Some((started, meter)) = lock(&self.conversation(conversation).meter).clone() else {
            return;
        };
        let _ = self
            .store
            .change_goal_state(conversation, |goal| match goal {
                Some(mut goal) if goal.started_ms == started => {
                    meter.write(&mut goal);
                    Ok(Some(goal))
                }
                _ => Err("another goal".into()),
            });
    }

    /// The turn that read `answers` is stored: a server that starts again has
    /// them in the history, and must not give them a second time.
    pub(crate) fn answers_read<'a>(&self, answers: impl IntoIterator<Item = &'a ContentPart>) {
        for answer in answers {
            // A background command has no row, and nothing is written.
            if let ContentPart::Answer { ticket, .. } = answer {
                let _ = self.store.answer_read(i64::from(*ticket));
            }
        }
    }

    /// The number of the next ticket, whatever runs it: durable tickets are
    /// registered with it, and the background commands of a turn draw it too
    /// when the registry exists, so that no two tickets share a number.
    pub(crate) fn next_ticket(&self) -> i64 {
        self.next.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// Registers a new ticket, `running`; its number comes from the counter
    /// and is never reused.
    pub fn insert(
        &self,
        conversation: i64,
        caller: &str,
        target: &str,
        kind: &str,
        input: &str,
    ) -> Result<TaskInfo, String> {
        let id = self.next_ticket();
        let info = self
            .store
            .insert_task(id, conversation, caller, target, kind, input)?;
        self.changed(conversation, false);
        Ok(info)
    }

    /// Changes the state of a ticket, with its result once over.
    pub fn set_state(
        &self,
        id: i64,
        state: TaskState,
        result: Option<String>,
        is_error: Option<bool>,
    ) -> Result<(), String> {
        self.store
            .set_task_state(id, state, result.as_deref(), is_error)?;
        if state != TaskState::Running {
            lock(&self.running).remove(&id);
        }
        Ok(())
    }

    /// Stops a running ticket: cuts its work and writes `stopped`.
    pub(crate) fn stop(&self, id: i64) -> Result<TaskInfo, String> {
        let info = self.get(id)?.ok_or_else(|| format!("no ticket #{id}"))?;
        let Some(running) = lock(&self.running).remove(&id) else {
            return Err(format!("ticket #{id} is not running"));
        };
        running.abort.abort();
        self.set_state(
            id,
            TaskState::Stopped,
            Some("stopped on request".into()),
            Some(true),
        )?;
        self.changed(info.conversation, false);
        self.get(id)?.ok_or_else(|| format!("no ticket #{id}"))
    }

    /// Ends what works for a conversation about to be deleted, and drops what
    /// was to be handed over to it. A `cron` run is left out: it follows a turn
    /// of the conversation, and ends with it.
    pub(crate) fn forget(&self, conversation: i64) {
        self.conversation(conversation).forget();
        for task in self.list(conversation).unwrap_or_default() {
            if task.state == TaskState::Running && task.kind != crate::cron::KIND {
                // Over meanwhile: nothing left to stop.
                let _ = self.stop(task.id);
            }
        }
    }

    /// What `job` answers for a durable ticket of `conversation`, whichever
    /// turn started it: its state, how long it has run, its result cut
    /// short; with `stop`, ends it. A ticket of another conversation is
    /// refused.
    pub(crate) fn job(&self, conversation: i64, ticket: u32, stop: bool) -> Result<String, String> {
        let id = i64::from(ticket);
        let info = self
            .get(id)?
            .ok_or_else(|| format!("no ticket #{ticket}: it is unknown"))?;
        if info.conversation != conversation {
            return Err(format!("ticket #{ticket} belongs to another conversation"));
        }
        let ran = || {
            let end = info.ended.unwrap_or_else(now_ms);
            (end - info.created).max(0) / 1000
        };
        match info.state {
            TaskState::Running if stop => {
                self.stop(id)?;
                Ok(format!(
                    "#{ticket}: {} is stopped; its answer will be \"stopped on request\"",
                    info.target
                ))
            }
            TaskState::Running => Ok(format!(
                "#{ticket}: {} is still working, running for {} s",
                info.target,
                ran()
            )),
            TaskState::Done => {
                let result = info.result.unwrap_or_default();
                let how = if info.is_error == Some(true) {
                    "failed"
                } else {
                    "finished"
                };
                Ok(format!(
                    "#{ticket} ({}) {how} after {} s: {}",
                    info.target,
                    ran(),
                    veloce_tools::truncate(result)
                ))
            }
            TaskState::Stopped => Ok(format!(
                "#{ticket} ({}) was stopped after {} s",
                info.target,
                ran()
            )),
            TaskState::Interrupted => Ok(format!(
                "#{ticket} ({}) was interrupted, the server having restarted, after {} s",
                info.target,
                ran()
            )),
        }
    }

    /// The delivery state of a conversation's tickets.
    pub(crate) fn conversation(&self, id: i64) -> Arc<ConversationTasks> {
        lock(&self.conversations)
            .entry(id)
            .or_insert_with(|| Arc::new(ConversationTasks::default()))
            .clone()
    }

    /// The conversations whose tickets changed.
    pub(crate) fn subscribe(&self) -> broadcast::Receiver<Change> {
        self.changes.subscribe()
    }

    fn changed(&self, conversation: i64, answered: bool) {
        // Nobody listening is not an error.
        let _ = self.changes.send(Change {
            conversation,
            answered,
        });
    }

    /// Keeps a permission request of a ticket until it is answered: shown by
    /// the pulse of the conversation, refused once the delay is over.
    fn watch_permission(self: &Arc<Self>, conversation: i64, mut request: Request) {
        let expires = std::time::UNIX_EPOCH.elapsed().unwrap_or_default() + ANSWER_TIMEOUT;
        request.shown.expires_at = Some(expires.as_secs());
        let call_id = request.shown.call_id.clone();
        let tasks = self.conversation(conversation);
        lock(&tasks.requests).push(request);
        self.changed(conversation, false);
        let store = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(ANSWER_TIMEOUT).await;
            // Refused at the expiry, if nobody answered meanwhile.
            if tasks.answer(&call_id, false) {
                store.changed(conversation, false);
            }
        });
    }

    /// Runs `build` as a durable ticket, on the runtime: its events reach
    /// the interfaces only while the calling turn runs, and its answer is
    /// written in the registry, then given to the turn under way or kept
    /// for the next. Returns the ticket number given to the model.
    pub(crate) fn spawn_durable(
        self: &Arc<Self>,
        info: &TaskInfo,
        calling_turn: Option<u64>,
        call_id: String,
        build: impl FnOnce(mpsc::Sender<Event>, Desk) -> BoxFuture<'static, Result<String, String>>
        + Send
        + 'static,
    ) -> Result<u32, String> {
        let ticket = match u32::try_from(info.id) {
            Ok(ticket) => ticket,
            Err(_) => {
                let _ = self.stop(info.id);
                return Err("ticket number too large".into());
            }
        };
        let (events, mut received) = mpsc::channel::<Event>(64);
        let (permissions, desk) = mpsc::unbounded_channel::<(String, bool)>();
        let desk: Desk = Arc::new(tokio::sync::Mutex::new(desk));
        let (abort, registration) = AbortHandle::new_pair();
        lock(&self.running).insert(info.id, Running { abort });
        let work = build(events, desk);
        let store = self.clone();
        let id = info.id;
        let conversation = info.conversation;
        let target = info.target.clone();
        // A cron run answers in its conversation itself: its answer is
        // already there, and given again to the next turn it would only be
        // read twice.
        let deliver = info.kind != crate::cron::KIND;
        if deliver {
            lock(&self.conversation(conversation).open).insert(id);
        }
        tokio::spawn(async move {
            let mut said = Said {
                ticket: id,
                calling_turn,
                permissions,
                arguments: HashMap::new(),
                requested: HashMap::new(),
            };
            let mut work = Box::pin(Abortable::new(work, registration));
            let outcome = loop {
                tokio::select! {
                    outcome = &mut work => break outcome,
                    event = received.recv() => match event {
                        Some(event) => said.route(&store, conversation, event),
                        // The consultation holds the sender until it ends.
                        None => break (&mut work).await,
                    },
                }
            };
            // What the consultation said last, before its answer.
            drop(work);
            while let Some(event) = received.recv().await {
                said.route(&store, conversation, event);
            }
            // Over, stopped or not: what it asked is no longer to answer.
            lock(&store.conversation(conversation).requests).retain(|r| r.ticket != id);
            let (content, is_error, over) = match outcome {
                Ok(Ok(text)) => (text, false, true),
                Ok(Err(error)) => (error, true, true),
                // Stopped on request: the stop wrote the registry already.
                Err(_) => ("stopped on request".into(), true, false),
            };
            if over {
                let _ = store.set_state(id, TaskState::Done, Some(content.clone()), Some(is_error));
            }
            let mut kept = false;
            if deliver {
                // Before the answer, which may start a turn.
                store.count(conversation);
                let answer = ContentPart::Answer {
                    call_id,
                    ticket,
                    bot: target,
                    content: veloce_tools::truncate(content),
                    is_error,
                    command: None,
                };
                // Until the turn that reads it is stored, whatever happens to
                // the server.
                let _ = store.store.keep_answer(id, &answer);
                kept = store.conversation(conversation).deliver(id, answer);
            }
            // Who stopped it knows already.
            store.changed(conversation, kept && over);
        });
        Ok(ticket)
    }
}

/// What a durable ticket says while it works.
struct Said {
    ticket: i64,
    calling_turn: Option<u64>,
    permissions: mpsc::UnboundedSender<(String, bool)>,
    /// Arguments of the calls without a result yet, to show with a request.
    arguments: HashMap<String, Value>,
    /// Their requests as received, kept with what they changed after the
    /// calling turn.
    requested: HashMap<String, Event>,
}

impl Said {
    /// Sends it to the interfaces, but only while its calling turn runs: after
    /// it, only a permission request shows, through the pulse, and nothing
    /// wakes anybody.
    fn route(&mut self, store: &Arc<TaskStore>, conversation: i64, event: Event) {
        let (bot, inner) = innermost(&event);
        match inner {
            Event::ToolCallRequested { call, .. } => {
                self.arguments
                    .insert(call.id.clone(), call.arguments.clone());
                self.requested.insert(call.id.clone(), event.clone());
            }
            Event::ToolResult { call_id, .. } => {
                self.arguments.remove(call_id);
            }
            Event::PermissionAsked {
                call_id,
                summary,
                reason,
                ..
            } => {
                let arguments = self.arguments.get(call_id);
                let shown = PulsePermission {
                    call_id: call_id.clone(),
                    summary: summary.clone(),
                    reason: reason.clone(),
                    expires_at: None,
                    bot: bot.map(str::to_owned),
                    arguments: arguments
                        .filter(|a| a.to_string().len() <= MAX_ARGUMENTS)
                        .cloned(),
                };
                let request = Request {
                    ticket: self.ticket,
                    shown,
                    answer: self.permissions.clone(),
                };
                store.watch_permission(conversation, request);
            }
            _ => {}
        }
        let Some(turn) = self.calling_turn else {
            return;
        };
        let tasks = store.conversation(conversation);
        let active = lock(&tasks.active);
        if let Some(active) = active.as_ref().filter(|active| active.id == turn) {
            let _ = active.events.send(event);
            return;
        }
        drop(active);
        self.keep_changes(store, conversation, event);
    }

    /// What a call changed once the calling turn is over goes to the traces,
    /// with the request of the call: it is read when the conversation is.
    fn keep_changes(&self, store: &TaskStore, conversation: i64, event: Event) {
        let (bot, Event::FilesChanged { call_id, .. }) = innermost(&event) else {
            return;
        };
        let (
            Some(bot),
            Event::Delegated {
                call_id: Some(outer),
                ..
            },
        ) = (bot, &event)
        else {
            return;
        };
        let requested = self.requested.get(call_id).cloned();
        let trace = Trace {
            call_id: outer.clone(),
            bot: bot.to_owned(),
            appearance: None,
            started_ms: 0,
            ended_ms: 0,
            events: requested.into_iter().chain([event.clone()]).collect(),
        };
        let _ = store.store.add_trace(&chat_key(conversation), &trace);
    }
}

/// The event itself, however deep it is wrapped, and the bot that says it.
fn innermost(mut event: &Event) -> (Option<&str>, &Event) {
    let mut from = None;
    while let Event::Delegated {
        bot, event: inner, ..
    } = event
    {
        (from, event) = (Some(bot.as_str()), inner);
    }
    (from, event)
}

/// Milliseconds since the epoch.
fn now_ms() -> i64 {
    std::time::UNIX_EPOCH
        .elapsed()
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// A poisoned lock still holds usable data.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
