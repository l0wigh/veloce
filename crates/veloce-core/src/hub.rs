//! Open conversations, shared between several interfaces: this is what lets
//! two windows see the same thing.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use chrono::Local;
use futures::future::{BoxFuture, FutureExt};
use tokio::sync::{broadcast, mpsc};
use tokio::time::Instant;
use veloce_memory::{UsageRow, chat_key, line_key};
use veloce_policy::{Checkpoints, turn_id};
use veloce_proto::{
    Activity, Command, ContentPart, Conversation, ConversationState, CronJob, CronSpec, Effort,
    Event, GoalPhase, GoalReason, GoalState, Message, Note, Overlap, PlanPhase, PlanState, Pulse,
    PulsePermission, Reply, Role, TaskInfo, TaskState, Trace, Undone,
};
use veloce_tools::{Doomed, Processes, Removal};

use crate::agent::{Desk, Origin, Tally};
use crate::config::ConfigError;
use crate::cron;
use crate::cron_tool;
use crate::goal;
use crate::journal::Journal;
use crate::later::Consultation;
use crate::pulse::Tracker;
use crate::questions::{self, Standing};
use crate::session::{Handle, Marks, Session};
use crate::tasks::{ANSWER_TIMEOUT, TaskStore};
use crate::team::Team;

/// Longest title, in characters.
const MAX_TITLE: usize = 200;
/// Least delay between two pulses of a conversation, but for the changes
/// that cannot wait.
const PULSE_EVERY: Duration = Duration::from_millis(500);

/// What may be worth telling someone who is away.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Notable {
    /// A permission is asked, by the bot or one that works for it.
    Permission,
    /// The turn is over; one stopped by the user is not told.
    Finished,
    Failed,
    /// The bot proposed a plan, which waits for the human.
    PlanReady,
    /// The bot reported on the plan, which waits for the human to close it.
    ReportReady,
    /// The bot asked questions with `ask_user`, which wait for the human.
    Questions,
    /// The bot reported that the goal is reached: the human confirms.
    GoalReported,
    /// The goal ended on its own, for this reason (never the human's Stop).
    GoalStopped(GoalReason),
    /// The goal waits for the human to resume it, for this reason.
    GoalPaused(GoalReason),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub conversation: i64,
    pub bot: String,
    pub what: Notable,
}

struct Live {
    id: i64,
    bot: String,
    notices: broadcast::Sender<Notice>,
    /// Folder of the conversation; it is closed when the folder changes.
    folder: Option<String>,
    commands: mpsc::Sender<Command>,
    events: broadcast::Sender<Event>,
    status: Mutex<Status>,
    /// Turns that may be stored already but are still in the journal.
    marks: Marks,
    /// Plan mode, the one the agent reads at each step.
    plan: Arc<AtomicBool>,
    /// Copilot mode, the same.
    copilot: Arc<AtomicBool>,
    /// A plan, a report or questions were announced during the turn under way.
    plan_told: AtomicBool,
    /// The end, the report or the pause of a goal was announced: the end of
    /// the turn that carried it has nothing more to tell.
    goal_told: AtomicBool,
    activity: broadcast::Sender<Activity>,
    pulses: broadcast::Sender<Pulse>,
    /// Numbers of the conversations whose `unread` changed.
    changes: broadcast::Sender<i64>,
    /// To keep what consulted bots did and how they look.
    team: Team,
}

#[derive(Default)]
struct Status {
    /// Messages sent whose turn has not ended.
    turns: usize,
    /// Pending requests, the oldest first, given again to an interface that
    /// arrives: the bot and its durable tickets may ask at the same time.
    pending: Vec<(String, Event)>,
    /// What the history lacks of the turns not ended.
    journal: Journal,
    /// Last state published.
    told: Option<ConversationState>,
    /// Whether the last state published said that questions wait.
    told_awaiting: bool,
    /// A series of `ask_user` was shown and nothing was sent since.
    awaiting: bool,
    /// Where the goal stands.
    goal: Option<GoalPhase>,
    /// The goal waits for background work of the bot, and starts no turn.
    goal_waiting: bool,
    told_goal: Option<GoalPhase>,
    /// First and last event of each call served by a consulted bot, in
    /// milliseconds: the journal does not date what it holds.
    spans: HashMap<String, (u64, u64)>,
    /// What the events say of the work under way.
    pulse: Tracker,
    /// Milliseconds at which the conversation stopped being idle.
    started: Option<u64>,
    /// Last pulse sent, and when.
    told_pulse: Option<Pulse>,
    pulse_sent: Option<Instant>,
    /// A change of the pulse waits to be sent, by `flush`.
    pulse_dirty: bool,
    /// A `flush` is scheduled.
    pulse_armed: bool,
    /// The durable tickets of the conversation, shown in the pulse.
    tasks: Option<Arc<TaskStore>>,
}

impl Status {
    fn state(&self) -> ConversationState {
        if !self.pending.is_empty() {
            ConversationState::Permission
        } else if self.turns > 0
            || (self.goal == Some(GoalPhase::Running) && !self.awaiting && !self.goal_waiting)
        {
            // A goal that runs starts its turns by itself: the conversation is
            // not idle between two, only while it waits for the human or, as
            // without a goal, for background work: an update may go on then.
            ConversationState::Running
        } else {
            ConversationState::Idle
        }
    }

    /// The request about `call_id` no longer waits; `false` if none did.
    fn settle(&mut self, call_id: &str) -> bool {
        let waiting = self.pending.len();
        self.pending.retain(|(id, _)| id != call_id);
        let matched = self.pending.len() < waiting;
        if matched {
            self.journal.answered(call_id);
        }
        matched
    }

    /// Keeps what the state depends on.
    fn follow_goal(&mut self, goal: Option<&GoalState>) {
        self.goal = goal.map(|g| g.phase);
        self.goal_waiting = goal.is_some_and(|g| g.waiting);
    }

    /// Questions wait for the human: only once the turn that asked is over.
    fn awaiting_answer(&self) -> bool {
        self.awaiting && self.state() == ConversationState::Idle
    }

    fn pulse(&self, conversation: i64, bot: &str) -> Pulse {
        let awaiting_answer = self.awaiting_answer();
        let tasks = (self.tasks.as_ref())
            .and_then(|t| t.list(conversation).ok())
            .unwrap_or_default();
        Pulse {
            conversation,
            bot: bot.to_owned(),
            state: self.state(),
            awaiting_answer,
            turn_started_at: self.started,
            last_tool: self.pulse.last_tool.clone(),
            // The end of a ticket is an event only at the next turn: until
            // then, the registry says which ones still work.
            calls: (self.pulse.calls.iter())
                .filter(|call| {
                    let ticket = call.ticket.filter(|_| call.background).map(i64::from);
                    !tasks
                        .iter()
                        .any(|t| Some(t.id) == ticket && t.state != TaskState::Running)
                })
                .cloned()
                .collect(),
            tasks,
            judged: self.pulse.judged.clone(),
            permission: self
                .pending
                .first()
                .and_then(|(call_id, event)| match peeled(event) {
                    Event::PermissionAsked {
                        summary,
                        reason,
                        expires_at,
                        ..
                    } => Some(PulsePermission {
                        call_id: call_id.clone(),
                        summary: summary.clone(),
                        reason: reason.clone(),
                        expires_at: *expires_at,
                        bot: None,
                        arguments: None,
                    }),
                    _ => None,
                })
                // Asked by a ticket whose turn is over: no event told it.
                .or_else(|| self.tasks.as_ref()?.conversation(conversation).request()),
            questions: if awaiting_answer {
                self.pulse.questions
            } else {
                0
            },
            goal: self.goal,
            plan: self.pulse.plan,
        }
    }
}

/// The event that a consulted bot sent, inside its wrapping.
fn peeled(mut event: &Event) -> &Event {
    while let Event::Delegated { event: inner, .. } = event {
        event = inner;
    }
    event
}

/// A change that the overview must not hold back.
fn urgent(told: &Pulse, now: &Pulse) -> bool {
    told.state != now.state
        || told.tasks != now.tasks
        || told.awaiting_answer != now.awaiting_answer
        || told.permission.as_ref().map(|p| &p.call_id)
            != now.permission.as_ref().map(|p| &p.call_id)
        || told.questions != now.questions
        || told.goal != now.goal
        || told.plan != now.plan
}

/// A poisoned lock still holds usable data.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What an interface receives when it opens a conversation.
pub struct Opened {
    pub conversation: Conversation,
    pub summary: Option<String>,
    pub history: Vec<Message>,
    pub events: broadcast::Receiver<Event>,
    /// What happened since the running turn started, its messages included,
    /// to apply after the history: `events` goes on from there.
    pub replay: Vec<Event>,
    /// What the consulted bots did for the calls of `history`.
    pub traces: Vec<Trace>,
    /// The usage lines and the lessons of the turns of `history`, each on its
    /// last message. To show again, not to celebrate.
    pub notes: Vec<Note>,
    /// When the calls to other bots seen in `replay` began, in milliseconds:
    /// `(call_id, started_ms)`.
    pub started: Vec<(String, u64)>,
}

pub struct Hub {
    team: Team,
    open: Mutex<HashMap<i64, Arc<Live>>>,
    /// Never blocks: a subscriber too slow loses the oldest changes.
    activity: broadcast::Sender<Activity>,
    /// Same, for the summaries of the overview.
    pulses: broadcast::Sender<Pulse>,
    /// The numbers of the conversations that turned unread or were read.
    changes: broadcast::Sender<i64>,
    notices: broadcast::Sender<Notice>,
    /// Held while a turn starts and while one is undone: never both at once.
    /// `true` while new turns are refused, see [`Hub::close`].
    folders: Mutex<bool>,
    /// Being deleted: not to be opened again meanwhile.
    deleting: Mutex<HashSet<i64>>,
    /// The cron jobs whose run is being started: from the look at the last
    /// ticket to the write of the new one, a second start of the same job
    /// (a tick and a `cron.run` at once) would not see the first.
    launching: Mutex<HashSet<String>>,
}

/// Holds a cron job in [`Hub::launching`] until its run is started.
struct Launching<'a> {
    hub: &'a Hub,
    id: String,
}

impl Drop for Launching<'_> {
    fn drop(&mut self) {
        lock(&self.hub.launching).remove(&self.id);
    }
}

/// New turns are refused while this lives: see [`Hub::close`].
pub struct Closed(Arc<Hub>);

impl Drop for Closed {
    fn drop(&mut self) {
        *lock(&self.0.folders) = false;
    }
}

/// Keeps conversations closed until their deletion is over.
struct Deleting<'a> {
    hub: &'a Hub,
    ids: Vec<i64>,
}

impl Drop for Deleting<'_> {
    fn drop(&mut self) {
        let mut deleting = lock(&self.hub.deleting);
        self.ids.iter().for_each(|id| {
            deleting.remove(id);
        });
    }
}

fn asked(event: &Event) -> Option<&str> {
    match event {
        Event::PermissionAsked { call_id, .. } => Some(call_id),
        Event::Delegated { event, .. } => asked(event),
        _ => None,
    }
}

/// Tells the interfaces when an unanswered request will be refused.
fn dated(mut event: Event, expires: u64) -> Event {
    match &mut event {
        Event::PermissionAsked { expires_at, .. } => *expires_at = Some(expires),
        Event::Delegated { event: inner, .. } => {
            **inner = dated(std::mem::replace(inner.as_mut(), Event::Idle), expires);
        }
        _ => {}
    }
    event
}

fn not_found(id: i64) -> String {
    veloce_i18n::t!("core.hub.conversation_not_found", id = id)
}

/// Retries while a closed session releases its lock.
async fn released<T>(mut action: impl FnMut() -> Result<T, String>) -> Result<T, String> {
    for _ in 0..50 {
        match action() {
            Err(e) if e == veloce_memory::ALREADY_OPEN => {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            done => return done,
        }
    }
    action()
}

/// Holds only a weak reference: removing the conversation from the hub closes it.
async fn forward(live: Weak<Live>, mut events: mpsc::Receiver<Event>) {
    while let Some(mut event) = events.recv().await {
        let Some(live) = live.upgrade() else {
            return;
        };
        let asking = asked(&event).map(str::to_owned);
        if asking.is_some() {
            let now = std::time::UNIX_EPOCH.elapsed().unwrap_or_default();
            event = dated(event, (now + ANSWER_TIMEOUT).as_secs());
        }
        // A plan or a report is what the human is told of; the end of the turn
        // that carried it would replace that notification with a lesser one.
        let planned = if event.ends_turn() {
            live.plan_told.swap(false, Ordering::SeqCst)
        } else {
            false
        };
        // While a goal runs, each turn ends without a word: the loop goes on.
        // Read from the events, in order: the session is ahead of this task.
        let goal_over = if event.ends_turn() {
            live.goal_told.swap(false, Ordering::SeqCst)
                || lock(&live.status).goal == Some(GoalPhase::Running)
        } else {
            false
        };
        let what = match &event {
            _ if asking.is_some() => Some(Notable::Permission),
            Event::Goal { goal: Some(g) } => {
                let what = match (g.phase, g.reason) {
                    (GoalPhase::Reported, _) => Some(Notable::GoalReported),
                    (GoalPhase::Stopped, Some(reason)) if reason != GoalReason::Stop => {
                        Some(Notable::GoalStopped(reason))
                    }
                    (GoalPhase::Paused, Some(reason)) => Some(Notable::GoalPaused(reason)),
                    _ => None,
                };
                if what.is_some() {
                    live.goal_told.store(true, Ordering::SeqCst);
                }
                what
            }
            Event::Plan { plan: Some(p) } if p.phase == PlanPhase::Proposed => {
                live.plan_told.store(true, Ordering::SeqCst);
                Some(Notable::PlanReady)
            }
            Event::Plan { plan: Some(p) } if p.phase == PlanPhase::Reported => {
                live.plan_told.store(true, Ordering::SeqCst);
                Some(Notable::ReportReady)
            }
            Event::Questions { .. } => {
                live.plan_told.store(true, Ordering::SeqCst);
                Some(Notable::Questions)
            }
            Event::MessageEnd { .. } if planned || goal_over => None,
            Event::MessageEnd { .. } => Some(Notable::Finished),
            Event::Error { .. } if goal_over => None,
            Event::Error { .. } => Some(Notable::Failed),
            _ => None,
        };
        if let Some(what) = what {
            // Never waits: a slow reader loses the oldest. Nobody reading is fine.
            let _ = live.notices.send(Notice {
                conversation: live.id,
                bot: live.bot.clone(),
                what,
            });
        }
        if let Some(call_id) = asking.clone() {
            let live = Arc::downgrade(&live);
            tokio::spawn(async move {
                tokio::time::sleep(ANSWER_TIMEOUT).await;
                if let Some(live) = live.upgrade() {
                    live.answer(call_id, false).await;
                }
            });
        }
        // Kept and sent under one lock: a window arriving gets it either way,
        // never both.
        // Streaming text says nothing to the overview.
        let streaming = matches!(
            peeled(&event),
            Event::Delta { .. } | Event::ReasoningDelta { .. }
        );
        live.update_as(!streaming, |s| {
            if !streaming {
                s.pulse.apply(&event, now_ms());
            }
            if let Some(call_id) = asking {
                s.pending.push((call_id, event.clone()));
            }
            if matches!(event, Event::Questions { .. }) {
                s.awaiting = true;
            }
            match &event {
                Event::Goal { goal } => s.follow_goal(goal.as_ref()),
                // The session starts a turn by itself.
                Event::Nudged { .. } => s.turns += 1,
                // Questions end their turn: this one read a message sent before
                // they were shown, and they no longer wait.
                Event::MessageStart { .. } => s.awaiting = false,
                _ => {}
            }
            // These messages will not have a turn of their own.
            if let Event::Absorbed { count, .. } = event {
                s.turns = s.turns.saturating_sub(count);
            }
            if let Event::Delegated {
                call_id: Some(call),
                ..
            } = &event
            {
                let now = now_ms();
                s.spans.entry(call.clone()).or_insert((now, now)).1 = now;
            }
            if event.ends_turn() || matches!(event, Event::Passed { .. }) {
                s.turns = s.turns.saturating_sub(1);
                s.pending.clear();
                s.pulse.end_turn(false);
                // The human who stopped the turn knows how it ended.
                if matches!(event, Event::MessageEnd { .. } | Event::Error { .. }) {
                    live.unread();
                }
                live.keep_traces(s);
                live.keep_notes(s, &event);
                s.journal.turn_over();
                lock(&live.marks).pop_front();
            } else {
                s.journal.push(&event);
                live.spill_traces(s);
            }
            // Nobody listening is not an error.
            let _ = live.events.send(event);
        });
        live.arm();
    }
    // The session is gone: nothing runs anymore.
    if let Some(live) = live.upgrade() {
        live.update(|s| {
            s.turns = 0;
            s.pending.clear();
            s.pulse.end_turn(true);
            live.keep_traces(s);
            s.journal.clear();
        });
    }
}

/// The text of a message: its text parts, joined.
fn text_of(message: &Message) -> String {
    message
        .content
        .iter()
        .filter_map(|part| match part {
            ContentPart::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("")
}

/// Where the prompt of a cron run is among the messages stored after `mark`, in
/// order: a turn is stored when it ends. Sent while a turn was running, the
/// prompt was read by that turn, beside the results of its tools.
fn prompts_after(saved: &[(i64, Message)], mark: i64, prompt: &str) -> Vec<usize> {
    let ours = |message: &Message| match message.role {
        Role::User => text_of(message).trim() == prompt,
        Role::Tool => text_of(message).contains(prompt),
        _ => false,
    };
    let after = saved.iter().enumerate().filter(|(_, (id, _))| *id > mark);
    after
        .filter(|(_, (_, message))| ours(message))
        .map(|(i, _)| i)
        .collect()
}

/// Milliseconds since the epoch.
fn now_ms() -> u64 {
    std::time::UNIX_EPOCH
        .elapsed()
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

impl Live {
    /// A turn of the bot ended: the conversation is unread until someone reads
    /// it. A failure only costs the dot.
    fn unread(&self) {
        let Ok(store) = self.team.store() else {
            return;
        };
        if store.turn_ended(self.id).is_ok() {
            // Nobody listening is not an error.
            let _ = self.changes.send(self.id);
        }
    }

    /// Stores what the consulted bots did since the last time, one trace per
    /// first-level call, before the journal forgets it. The events of an ask
    /// that goes on after its turn come with a later call: both are joined
    /// when read. A failure is not worth stopping the turn: the exchange then
    /// shows as it did before traces existed.
    fn keep_traces(&self, status: &mut Status) {
        let mut events = status.journal.take_lost();
        events.extend(status.journal.events());
        let spans = std::mem::take(&mut status.spans);
        self.store_traces(events, &spans);
    }

    /// What trimming took out of the journal goes to the traces right away:
    /// the journal is bounded, the traces are not.
    fn spill_traces(&self, status: &mut Status) {
        let events = status.journal.take_lost();
        if !events.is_empty() {
            self.store_traces(events, &status.spans);
        }
    }

    fn store_traces(&self, events: Vec<Event>, spans: &HashMap<String, (u64, u64)>) {
        let mut calls: Vec<(String, Vec<Event>)> = Vec::new();
        for event in events {
            let Event::Delegated {
                call_id: Some(call),
                ..
            } = &event
            else {
                continue;
            };
            match calls.iter_mut().find(|(c, _)| c == call) {
                Some((_, events)) => events.push(event),
                None => calls.push((call.clone(), vec![event])),
            }
        }
        let Ok(store) = self.team.store() else {
            return;
        };
        let config = self.team.config().ok();
        for (call_id, events) in calls {
            let Some(Event::Delegated { bot, .. }) = events.first() else {
                continue;
            };
            let (started_ms, ended_ms) = spans.get(&call_id).copied().unwrap_or_default();
            let trace = Trace {
                appearance: config
                    .as_ref()
                    .and_then(|c| c.bot(bot).ok())
                    .and_then(|b| b.appearance.clone()),
                bot: bot.clone(),
                call_id,
                started_ms,
                ended_ms,
                events,
            };
            let _ = store.add_trace(&chat_key(self.id), &trace);
        }
    }

    /// Stores what the turn that `end` closes showed besides its messages: the
    /// usage line and what was learned. They hang on the last message of the
    /// turn, which is the one before the next turn's mark if that turn began.
    /// A failure only costs the lines on the next reading.
    fn keep_notes(&self, status: &Status, end: &Event) {
        let notes = status.journal.notes(end);
        if notes.is_empty() {
            return;
        }
        let Ok(store) = self.team.store() else {
            return;
        };
        let key = chat_key(self.id);
        let next = lock(&self.marks).get(1).copied();
        let Some(anchor) = next.or_else(|| store.last_id(&key).ok()).filter(|a| *a > 0) else {
            return;
        };
        let _ = store.add_notes(&key, anchor, &notes);
    }

    /// Changes the status, publishing the state if it is another one. The
    /// lock is held while publishing, so that changes arrive in order.
    fn update<T>(&self, change: impl FnOnce(&mut Status) -> T) -> T {
        self.update_as(true, change)
    }

    /// `touched` is false for a change that cannot alter the pulse.
    fn update_as<T>(&self, touched: bool, change: impl FnOnce(&mut Status) -> T) -> T {
        let mut status = lock(&self.status);
        let done = change(&mut status);
        let state = status.state();
        let awaiting = status.awaiting_answer();
        let goal = status.goal;
        let changed = status.told.unwrap_or(ConversationState::Idle) != state
            || status.told_awaiting != awaiting
            || status.told_goal != goal;
        if changed {
            status.told = Some(state);
            status.told_awaiting = awaiting;
            status.told_goal = goal;
            self.publish(state, awaiting, goal);
        }
        if touched || changed {
            status.started = match state {
                ConversationState::Idle => None,
                _ => status.started.or_else(|| Some(now_ms())),
            };
            self.send_pulse(&mut status, false);
        }
        done
    }

    /// Sends the pulse if it changed: at once if it is urgent or if the last
    /// one is old enough (or if `force`), else it is left to [`Self::arm`].
    fn send_pulse(&self, status: &mut Status, force: bool) {
        let pulse = status.pulse(self.id, &self.bot);
        let told = status.told_pulse.as_ref();
        if told == Some(&pulse) {
            status.pulse_dirty = false;
            return;
        }
        let now = Instant::now();
        let due = status.pulse_sent.is_none_or(|t| now - t >= PULSE_EVERY);
        if force || due || told.is_none_or(|t| urgent(t, &pulse)) {
            status.told_pulse = Some(pulse.clone());
            status.pulse_sent = Some(now);
            status.pulse_dirty = false;
            // Nobody subscribed is not an error.
            let _ = self.pulses.send(pulse);
        } else {
            status.pulse_dirty = true;
        }
    }

    /// Makes sure that a pulse held back is sent in time: the last change is
    /// never lost.
    fn arm(self: &Arc<Self>) {
        let wait = {
            let mut status = lock(&self.status);
            if !status.pulse_dirty || status.pulse_armed {
                return;
            }
            status.pulse_armed = true;
            let since = status.pulse_sent.map_or(PULSE_EVERY, |t| t.elapsed());
            PULSE_EVERY.saturating_sub(since)
        };
        let live = Arc::downgrade(self);
        tokio::spawn(async move {
            tokio::time::sleep(wait).await;
            if let Some(live) = live.upgrade() {
                let mut status = lock(&live.status);
                status.pulse_armed = false;
                if status.pulse_dirty {
                    live.send_pulse(&mut status, true);
                }
            }
        });
    }

    fn publish(&self, state: ConversationState, awaiting_answer: bool, goal: Option<GoalPhase>) {
        // Nobody subscribed is not an error.
        let _ = self.activity.send(Activity {
            conversation: self.id,
            state,
            awaiting_answer,
            goal,
        });
    }

    /// Tells the windows that the goal changed. Nothing is kept: a window that
    /// opens reads the state with the conversation.
    fn tell_goal(&self, goal: Option<GoalState>) {
        self.update(|s| {
            s.follow_goal(goal.as_ref());
            // Nobody listening is not an error.
            let _ = self.events.send(Event::Goal { goal });
        });
    }

    fn state(&self) -> ConversationState {
        lock(&self.status).state()
    }

    /// Tells the windows that the plan changed. Nothing is kept: a window that
    /// opens reads the state with the conversation.
    fn tell_plan(&self, plan: Option<PlanState>) {
        self.update(|s| {
            // Not through `forward`: the overview is told here.
            s.pulse.plan = plan.as_ref().map(|p| p.phase);
            // Nobody listening is not an error.
            let _ = self.events.send(Event::Plan { plan });
        });
    }

    /// Only forwards the answer to a request that waits.
    async fn answer(&self, call_id: String, allow: bool) -> bool {
        // A durable ticket waits by itself, with or without a turn.
        let tasks = lock(&self.status).tasks.clone();
        let background = tasks.is_some_and(|t| t.conversation(self.id).answer(&call_id, allow));
        let matched = self.update(|s| s.settle(&call_id));
        if matched && !background {
            let answer = Command::Permission { call_id, allow };
            let _ = self.commands.send(answer).await;
        }
        matched || background
    }
}

/// A conversation closed while it was working is no longer doing anything.
impl Drop for Live {
    fn drop(&mut self) {
        let (told, goal) = {
            let status = lock(&self.status);
            (status.told, status.goal)
        };
        if told.is_some_and(|s| s != ConversationState::Idle) {
            self.publish(ConversationState::Idle, false, goal);
            let mut pulse = lock(&self.status).pulse(self.id, &self.bot);
            pulse.state = ConversationState::Idle;
            pulse.turn_started_at = None;
            pulse.calls.clear();
            pulse.permission = None;
            let _ = self.pulses.send(pulse);
        }
    }
}

/// What stops a goal that is not reached.
pub struct GoalLimits {
    pub max_turns: u32,
    pub cap_usd: Option<f64>,
    pub max_minutes: Option<u32>,
}

impl Hub {
    /// `team` must have an open database.
    pub fn new(mut team: Team) -> Self {
        team.processes = Processes::open(&team.global);
        // Only the server that holds the directory: another may be using them.
        if team.processes.is_some() {
            crate::changes::sweep(&team.global);
        }
        Self {
            team,
            open: Mutex::default(),
            activity: broadcast::channel(256).0,
            pulses: broadcast::channel(256).0,
            changes: broadcast::channel(256).0,
            notices: broadcast::channel(64).0,
            folders: Mutex::default(),
            deleting: Mutex::default(),
            launching: Mutex::default(),
        }
    }

    /// What the hub was built from: global folder, database, default folder.
    pub fn team(&self) -> &Team {
        &self.team
    }

    /// The processes that outlive turns; `None` if another server of this
    /// Veloce directory holds them.
    pub fn processes(&self) -> Option<&Arc<Processes>> {
        self.team.processes.as_ref()
    }

    /// The durable tickets, kept in the database; absent until a server opens
    /// the registry.
    pub fn tasks(&self) -> Result<&Arc<TaskStore>, ConfigError> {
        self.team
            .tasks
            .as_ref()
            .ok_or_else(|| Self::memory("no task registry".into()))
    }

    /// Stops a durable ticket of a conversation: cuts its work, writes
    /// `stopped`.
    pub fn stop_task(&self, conversation: i64, id: i64) -> Result<TaskInfo, ConfigError> {
        let tasks = self.tasks()?;
        let info = tasks
            .get(id)
            .map_err(Self::memory)?
            .ok_or_else(|| Self::memory(format!("no ticket #{id}")))?;
        if info.conversation != conversation {
            return Err(Self::memory(format!(
                "ticket #{id} belongs to another conversation"
            )));
        }
        let cut = info.kind == cron::KIND && self.cron_turn_is_ours(&info);
        let asked = tasks.conversation(conversation).asked_by(id);
        let stopped = tasks.stop(id).map_err(Self::memory)?;
        // Nobody waits for these answers anymore: they would hide, for the turn
        // under way, the request that still waits.
        let live = lock(&self.open).get(&conversation).cloned();
        if let Some(live) = live.filter(|_| !asked.is_empty()) {
            live.update(|s| {
                for call in &asked {
                    s.settle(call);
                }
            });
        }
        if cut {
            self.cut_turn(conversation);
        }
        Ok(stopped)
    }

    /// Whether the turn under way in the conversation of a `cron` ticket is
    /// the one of its run, so that stopping the ticket may cut it: the
    /// conversation is dedicated to a job of the bot, where nobody else
    /// asks anything, and no older run of it still goes, whose turn comes
    /// first. In a shared conversation the turn may be the human's: it is
    /// left alone, and only the ticket stops.
    fn cron_turn_is_ours(&self, info: &TaskInfo) -> bool {
        let Ok(jobs) = self.cronjobs() else {
            return false;
        };
        let dedicated = jobs.iter().any(|job| {
            job.dedicated && job.bot == info.target && job.conversation == Some(info.conversation)
        });
        let Ok(tasks) = self.tasks() else {
            return false;
        };
        let first = tasks.list(info.conversation).is_ok_and(|listed| {
            !listed.iter().any(|other| {
                other.id < info.id && other.kind == cron::KIND && other.state == TaskState::Running
            })
        });
        dedicated && info.state == TaskState::Running && first
    }

    /// Cuts the turn under way in an open conversation, as the Stop of an
    /// interface does; a closed conversation runs no turn.
    fn cut_turn(&self, conversation: i64) {
        let live = lock(&self.open).get(&conversation).cloned();
        if let Some(live) = live {
            let _ = live.commands.try_send(Command::Cancel);
        }
    }

    /// Replays a durable ticket as a new one, with the input kept in the
    /// registry, run server side: never any text from the interface.
    pub async fn restart_task(&self, conversation: i64, id: i64) -> Result<TaskInfo, ConfigError> {
        let tasks = self.tasks()?.clone();
        let info = tasks
            .get(id)
            .map_err(Self::memory)?
            .ok_or_else(|| Self::memory(format!("no ticket #{id}")))?;
        if info.conversation != conversation {
            return Err(Self::memory(format!(
                "ticket #{id} belongs to another conversation"
            )));
        }
        let input = tasks
            .input(id)
            .map_err(Self::memory)?
            .ok_or_else(|| Self::memory(format!("no ticket #{id}")))?;
        // A cron run is no consultation: it is replayed as a run of its job.
        if info.kind == cron::KIND {
            let jobs = self.cronjobs()?;
            let job = cron::job_of_ticket(&jobs, &info, &input).map_err(Self::memory)?;
            return self.run_cron(&job.id).await;
        }
        let stored = self
            .team
            .store()?
            .conversation(conversation)
            .map_err(Self::memory)?
            .ok_or_else(|| Self::memory(not_found(conversation)))?;
        let team = self.team.in_folder(stored.folder.as_deref())?;
        let model = stored.provider.clone().zip(stored.model.clone());
        let mut caller = team.agent_on(&info.caller, model.as_ref())?;
        caller.origin = Origin {
            conversation: Some(conversation),
            ..Origin::default()
        };
        caller.plan.store(stored.plan, Ordering::SeqCst);
        caller.copilot.store(stored.copilot, Ordering::SeqCst);
        // Work for the goal that runs: in its cap, as when the bot asks.
        caller.goal_meter = (stored.goal_state.as_ref())
            .filter(|g| g.phase == GoalPhase::Running)
            .map(|g| tasks.conversation(conversation).meter(g));
        // The bot called on, as the calling bot would have lent it.
        let checkpoint = turn_id();
        let mut target = if info.kind == "subagent" {
            caller.copy(&team).map_err(Self::memory)?
        } else {
            caller
                .delegate
                .as_ref()
                .ok_or_else(|| Self::memory("ask is not available".into()))?
                .agent(&info.target)
                .map_err(Self::memory)?
        };
        caller.lend(&mut target, &checkpoint);
        // In the conversation of the bot it was asked in, after what works there.
        let line = line_key(&info.target, info.thread.as_deref());
        let memory = team
            .store
            .clone()
            .map(|store| (store, format!("{}/{line}", chat_key(conversation))));
        let place =
            (info.kind == "ask").then(|| tasks.conversation(conversation).ranks.place(&line));
        let slot = (info.kind == "subagent").then(|| caller.crew_slots());
        let bot = info.target.clone();
        let asking = Arc::new(Mutex::new(Tally::default()));
        let created = tasks
            .insert(conversation, &info.caller, &line, &info.kind, &input)
            .map_err(Self::memory)?;
        let call_id = format!("restart-{id}");
        let build = move |events: mpsc::Sender<Event>, desk: Desk| {
            Consultation {
                agent: target,
                memory,
                input,
                id: 0,
                call_id,
                bot,
                events,
                desk,
                asking,
                place,
                slot,
            }
            .run()
        };
        tasks
            .spawn_durable(&created, None, format!("restart-{id}"), build)
            .map_err(Self::memory)?;
        Ok(created)
    }

    /// The cron jobs of every bot, as persisted.
    pub fn cronjobs(&self) -> Result<Vec<CronJob>, ConfigError> {
        self.team.store()?.cronjobs().map_err(Self::memory)
    }

    /// Adds a cron job to `bot`, as the RPC `cron.add` and the `cron` tool do:
    /// the bot must exist, the name, the prompt and the schedule are
    /// validated, a job already declared is refused, a conversation that is
    /// named must be one of the bot, and an enabled job gets its first next
    /// run. The `[[cron]]` table is written into the bot file and the job
    /// into the database, so the change survives the sync of the next
    /// startup.
    pub fn add_cron_job(&self, bot: &str, mut spec: CronSpec) -> Result<CronJob, ConfigError> {
        let _files = crate::config::bot_files();
        let config = self.team.config()?;
        config.bot(bot)?;
        // Everything that can be refused comes before the bot file is
        // written: a table left there for a job that was refused would be
        // out of reach of `remove`.
        let upcoming = cron::upcoming(&spec).map_err(Self::memory)?;
        let store = self.team.store()?;
        let id = format!("{bot}/{}", spec.name);
        let mut stored = config.stored_bot(bot)?;
        if stored.cron.iter().any(|old| old.name == spec.name) {
            return Err(Self::memory(format!("a cron job `{id}` already exists")));
        }
        // An empty text names no conversation, as leaving it out does.
        spec.conversation = spec
            .conversation
            .map(|named| named.trim().to_owned())
            .filter(|named| !named.is_empty());
        let conversation = cron::resolve_conversation(store, bot, spec.conversation.as_deref());
        if let (Some(named), None) = (&spec.conversation, conversation) {
            return Err(Self::memory(format!(
                "no conversation `{named}` of {bot}: name one of its own, or none"
            )));
        }
        // A job of this name taken out of the file by hand is still listed,
        // disabled: it is taken up again, with its history.
        let known = store.cronjob(&id).map_err(Self::memory)?.is_some();
        // The declaration goes into the bot file first: a job only in the
        // database would be disabled at the next sync. Should a write in the
        // database fail after it, `remove` still takes the table out.
        stored.cron.push(spec.clone());
        config.update_bot(&stored, None)?;
        let next_run = spec.enabled.then_some(upcoming);
        let job = CronJob {
            id: id.clone(),
            bot: bot.to_owned(),
            name: spec.name,
            schedule: spec.schedule,
            prompt: spec.prompt,
            conversation,
            dedicated: false,
            title: spec.title,
            enabled: spec.enabled,
            catch_up: spec.catch_up,
            on_overlap: spec.on_overlap,
            last_run: None,
            next_run,
            last_ticket: None,
            missed_run: None,
            missed_why: None,
        };
        store.upsert_cronjob(&job).map_err(Self::memory)?;
        if !known {
            return Ok(job);
        }
        // The upsert keeps the run state of a job it knows.
        store
            .set_cronjob_next_run(&id, next_run)
            .map_err(Self::memory)?;
        if let Some(conversation) = conversation {
            store
                .set_cronjob_conversation(&id, conversation, false)
                .map_err(Self::memory)?;
        }
        store
            .cronjob(&id)
            .map_err(Self::memory)?
            .ok_or_else(|| Self::memory(format!("no cron job `{id}`")))
    }

    /// Changes the declaration of a cron job, as the RPC `cron.update` does:
    /// everything but its name, its bot and whether it runs. Its history is
    /// kept, a changed schedule gets a next run from now, and nothing runs at
    /// once. Without a conversation, a job that shared one gets its own at its
    /// next run. A job whose table is gone from the file is refused.
    pub fn update_cron_job(&self, id: &str, mut spec: CronSpec) -> Result<CronJob, ConfigError> {
        let _files = crate::config::bot_files();
        let store = self.team.store()?;
        let job = store
            .cronjob(id)
            .map_err(Self::memory)?
            .ok_or_else(|| Self::memory(format!("no cron job `{id}`")))?;
        spec.name = job.name;
        let config = self.team.config()?;
        let mut stored = config.stored_bot(&job.bot)?;
        let Some(table) = stored.cron.iter_mut().find(|old| old.name == spec.name) else {
            return Err(Self::memory(format!(
                "cron job `{id}` is no longer in the file of its bot: add it again"
            )));
        };
        spec.enabled = job.enabled;
        // Everything that can be refused comes before the bot file is written.
        cron::upcoming(&spec).map_err(Self::memory)?;
        spec.conversation = spec
            .conversation
            .map(|named| named.trim().to_owned())
            .filter(|named| !named.is_empty());
        if let Some(named) = &spec.conversation
            && cron::resolve_conversation(store, &job.bot, Some(named)).is_none()
        {
            return Err(Self::memory(format!(
                "no conversation `{named}` of {}: name one of its own, or none",
                job.bot
            )));
        }
        *table = spec.clone();
        config.update_bot(&stored, None)?;
        // This table alone: the sync of the whole file would move the next
        // run of another job that is due and waits for the watcher.
        cron::sync_one(store, &job.bot, &spec).map_err(Self::memory)?;
        if spec.schedule == job.schedule {
            // The same for this one.
            store
                .set_cronjob_next_run(id, job.next_run)
                .map_err(Self::memory)?;
        }
        store
            .cronjob(id)
            .map_err(Self::memory)?
            .ok_or_else(|| Self::memory(format!("no cron job `{id}`")))
    }

    /// Removes a cron job, as the RPC `cron.remove` does. Its tickets are
    /// kept. The `[[cron]]` table leaves the bot file too: left there, it
    /// would declare the job again at the next sync. A job whose bot is
    /// gone, or a table the database does not know yet, is removed as well.
    pub fn remove_cron_job(&self, id: &str) -> Result<(), ConfigError> {
        let _files = crate::config::bot_files();
        let store = self.team.store()?;
        let known = store.cronjob(id).map_err(Self::memory)?.is_some();
        let config = self.team.config()?;
        // Left in a file that does not read, the table would come back.
        if let Some((bot, _)) = id.split_once('/') {
            config.readable(bot)?;
        }
        let mut declared = false;
        // The id is `<bot>/<name>`: only the file of a bot that exists is
        // read, whatever the text of the id.
        if let Some((bot, name)) = id.split_once('/')
            && config.bots.contains_key(bot)
            && let Ok(mut stored) = config.stored_bot(bot)
        {
            let before = stored.cron.len();
            stored.cron.retain(|spec| spec.name != name);
            declared = stored.cron.len() != before;
            if declared {
                config.update_bot(&stored, None)?;
            }
        }
        if !known && !declared {
            return Err(Self::memory(format!("no cron job `{id}`")));
        }
        store.delete_cronjob(id).map_err(Self::memory)
    }

    /// Sets whether a cron job runs, as the RPC `cron.enable` does. A job
    /// enabled again, or one that never ran, gets a next run from now: what
    /// passed while it was disabled is not run at once. The `[[cron]]` table
    /// of the bot file follows, so the sync of the next startup does not undo
    /// the change; a job whose table is gone from the file cannot be enabled.
    /// Returns the job as it is now.
    pub fn set_cron_job_enabled(&self, id: &str, enabled: bool) -> Result<CronJob, ConfigError> {
        let _files = crate::config::bot_files();
        let store = self.team.store()?;
        let mut job = store
            .cronjob(id)
            .map_err(Self::memory)?
            .ok_or_else(|| Self::memory(format!("no cron job `{id}`")))?;
        // Computed first: a schedule that no longer occurs is refused before
        // anything is written.
        let past = job.next_run.is_none_or(|next| next <= cron::unix_now());
        let next_run = if enabled && past && (!job.enabled || job.next_run.is_none()) {
            Some(cron::next_run(&job.schedule, Local::now()).map_err(Self::memory)?)
        } else {
            job.next_run
        };
        // The declaration follows: a table left unchanged in the bot file
        // would overwrite the change at the next sync.
        let config = self.team.config()?;
        config.readable(&job.bot)?;
        let declared = config.stored_bot(&job.bot).ok().and_then(|mut stored| {
            let index = stored.cron.iter().position(|spec| spec.name == job.name)?;
            stored.cron[index].enabled = enabled;
            Some(stored)
        });
        match declared {
            Some(stored) => config.update_bot(&stored, None)?,
            // Enabled in the database alone, the job would run until the
            // next startup, then be disabled again by the sync without a
            // word.
            None if enabled => {
                return Err(Self::memory(format!(
                    "cron job `{id}` is no longer in the file of its bot: add it again"
                )));
            }
            None => {}
        }
        store
            .set_cronjob_enabled(id, enabled)
            .map_err(Self::memory)?;
        store
            .set_cronjob_next_run(id, next_run)
            .map_err(Self::memory)?;
        job.enabled = enabled;
        job.next_run = next_run;
        Ok(job)
    }

    /// Syncs the `[[cron]]` tables of every bot file into the database, at
    /// startup before the watcher starts: new jobs are upserted, jobs removed
    /// from a file are disabled, and a job whose next run is past gets one
    /// from now — unless it catches up: what passed while the server was down
    /// is then kept, for the watcher to run once.
    pub fn sync_cronjobs(self: &Arc<Self>) -> Result<(), ConfigError> {
        // From here on, this hub is the one the `cron` tool talks to.
        cron_tool::wire(self);
        let config = self.team.config()?;
        let store = self.team.store()?;
        for (name, bot) in &config.bots {
            if let Err(e) = cron::sync(store, name, &bot.cron) {
                eprintln!("cron jobs of {name} not synced: {e}");
            }
        }
        // The jobs of a bot retired meanwhile no longer run; they stay
        // listed, with their tickets. Those of a bot whose file does not read
        // are left as they are: they run again once it is repaired.
        for job in store.cronjobs().map_err(Self::memory)? {
            let retired =
                !config.bots.contains_key(&job.bot) && !config.broken.contains_key(&job.bot);
            if job.enabled && retired {
                store
                    .set_cronjob_enabled(&job.id, false)
                    .map_err(Self::memory)?;
            }
        }
        Ok(())
    }

    /// Runs one cron job now, the way the watcher, an RPC `cron.run` and the
    /// `cron` tool all do: the conversation is resolved (a dedicated
    /// `cron: <name>` one is created at the first run and reused after, or a
    /// new one at each run for a job with a `title`), a
    /// durable ticket of kind `cron` is registered, and a turn of the bot is
    /// started in the conversation through its session — it alone can write
    /// there, the archive of an open conversation being locked by its live
    /// session.
    ///
    /// The ticket follows the turn through `spawn_durable`: the monitor below
    /// answers with the last text the bot wrote after the prompt, once no
    /// turn is outstanding any more, and the ticket is written `done` with
    /// that answer, truncated. Unlike other durable tickets, that answer is
    /// not given again to the next turn: it is already in the conversation.
    /// `task.stop` on the ticket also cuts the turn, in a conversation
    /// dedicated to the job; in a shared one the turn may be the human's,
    /// and only the ticket stops (see [`Hub::stop_task`]).
    pub async fn run_cron(&self, id: &str) -> Result<TaskInfo, ConfigError> {
        let store = self.team.store()?;
        let read = || {
            store
                .cronjob(id)
                .map_err(Self::memory)?
                .ok_or_else(|| Self::memory(format!("no cron job `{id}`")))
        };
        let mut job = read()?;
        // Two starts of a job that skips overlaps, at once: the second one
        // is skipped, as if the first had already written its ticket. Read
        // again once held, the job has the last ticket of a start just over.
        let _launching = if job.on_overlap == Overlap::Skip {
            if !lock(&self.launching).insert(id.to_owned()) {
                return Err(Self::memory(format!(
                    "cron job `{id}` skipped: a run of it is starting"
                )));
            }
            let held = Launching {
                hub: self,
                id: id.to_owned(),
            };
            job = read()?;
            Some(held)
        } else {
            None
        };
        if !job.enabled {
            return Err(Self::memory(format!("cron job `{id}` is disabled")));
        }
        // The bot may have been retired since the job was synced.
        self.team.config()?.bot(&job.bot)?;
        // Known before anything starts: a job whose schedule no longer
        // occurs does not run, rather than run and stay due for ever.
        let next = cron::next_run(&job.schedule, Local::now()).map_err(Self::memory)?;
        let tasks = self.tasks()?.clone();
        // Overlap: while the previous run still goes, this one is skipped and
        // only the next run is moved.
        if job.on_overlap == Overlap::Skip
            && let Some(ticket) = job.last_ticket
            && let Ok(Some(info)) = tasks.get(ticket)
            && info.state == TaskState::Running
        {
            store
                .set_cronjob_next_run(id, Some(next))
                .map_err(Self::memory)?;
            return Err(Self::memory(veloce_i18n::t!(
                "core.hub.cron_still_running",
                id = id,
                ticket = ticket
            )));
        }
        // The conversation: the stored one while it exists and is one of the
        // bot, else a dedicated one, created at the first run and reused
        // after. A conversation of another bot is never written in: the turn
        // would be that bot's, under its rights.
        // With a title, each run opens a new one.
        let stored = match job.conversation.filter(|_| job.title.is_none()) {
            Some(conversation) => store.conversation(conversation).map_err(Self::memory)?,
            None => None,
        };
        let (conversation, dedicated) = match stored {
            Some(stored) if stored.bot == job.bot => (stored.id, job.dedicated),
            _ => {
                let created = store
                    .create_conversation(&job.bot, None)
                    .map_err(Self::memory)?;
                let title = match &job.title {
                    Some(title) => cron::dated(title, Local::now()),
                    None => format!("cron: {}", job.name),
                };
                store.rename(created.id, &title).map_err(Self::memory)?;
                // Created for this job alone: what its runs leave there is
                // purged at each run.
                store
                    .set_cronjob_conversation(id, created.id, true)
                    .map_err(Self::memory)?;
                (created.id, true)
            }
        };
        // Subscribed before the send: no event of the turn is missed. The
        // ticket is registered once the conversation is known to open, so a
        // failure here leaves no ticket running for nothing.
        let (live, _) = self.live(conversation)?;
        let mut received = live.events.subscribe();
        let mark = store
            .last_id(&chat_key(conversation))
            .map_err(Self::memory)?;
        let created = tasks
            .insert(conversation, &job.bot, &job.bot, cron::KIND, &job.prompt)
            .map_err(Self::memory)?;
        // The runs of the job that still go wrote the same prompt before
        // ours: the monitor tells its own from theirs by their number.
        let input = tasks.input(created.id).ok().flatten();
        let ahead = tasks
            .list(conversation)
            .unwrap_or_default()
            .iter()
            .filter(|other| {
                other.id != created.id
                    && other.kind == cron::KIND
                    && other.state == TaskState::Running
                    && tasks.input(other.id).is_ok_and(|theirs| theirs == input)
            })
            .count();
        // The run is written on the job before the turn is sent: from here
        // on the job is no longer due and its ticket guards the overlap,
        // whatever becomes of the turn.
        let sent = match store.set_cronjob_run(id, cron::unix_now(), next, created.id) {
            Ok(()) => {
                self.send_with(conversation, job.prompt.clone(), None, Vec::new())
                    .await
            }
            Err(e) => Err(Self::memory(e)),
        };
        if let Err(e) = sent {
            let _ = tasks.set_state(created.id, TaskState::Done, Some(e.to_string()), Some(true));
            return Err(e);
        }
        // Held weakly, as everywhere in the hub: the monitor does not keep
        // open a conversation that is closed or deleted meanwhile.
        let watched = Arc::downgrade(&live);
        let history = store.clone();
        let prompt = job.prompt.trim().to_owned();
        let build =
            move |_: mpsc::Sender<Event>, _: Desk| -> BoxFuture<'static, Result<String, String>> {
                async move {
                    // A session runs one turn at a time and every sent message
                    // counts until its turn ends: when none is outstanding any
                    // more, ours has been answered.
                    //
                    // The turn that read our prompt is the first to end with
                    // it in the history. If it failed or was stopped, what
                    // the bot said before is not an answer.
                    let mut read = false;
                    let mut failed = None;
                    loop {
                        let event = received.recv().await;
                        if let Ok(event) = &event
                            && event.ends_turn()
                            && !read
                        {
                            let (_, saved) = history.load(&chat_key(conversation))?;
                            read = prompts_after(&saved, mark, &prompt).len() > ahead;
                            failed = match event {
                                Event::Error { message } => Some(message.clone()),
                                Event::Cancelled { .. } => Some("stopped on request".into()),
                                _ => None,
                            };
                        }
                        match event {
                            Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {
                                let Some(live) = watched.upgrade() else {
                                    return Err("the conversation was closed".into());
                                };
                                // What was sent is read to the end: how the
                                // turn ended comes last.
                                if lock(&live.status).turns == 0 && received.is_empty() {
                                    break;
                                }
                            }
                            Err(broadcast::error::RecvError::Closed) => {
                                return Err("the conversation was closed".into());
                            }
                        }
                    }
                    if let Some(why) = failed {
                        return Err(why);
                    }
                    // The answer: the last text the bot wrote after our prompt,
                    // before the next message of the human. Its tool calls come
                    // as assistant messages too, often without text.
                    let (_, saved) = history.load(&chat_key(conversation))?;
                    // The runs that still went when this one started come
                    // first, in their order.
                    let prompts = prompts_after(&saved, mark, &prompt);
                    let asked = prompts.get(ahead).or(prompts.last());
                    let answer = asked.and_then(|asked| {
                        saved[asked + 1..]
                            .iter()
                            .map(|(_, message)| message)
                            .take_while(|message| message.role != Role::User)
                            .filter(|message| message.role == Role::Assistant)
                            .map(text_of)
                            .filter(|text| !text.trim().is_empty())
                            .last()
                    });
                    match answer {
                        Some(text) => Ok(veloce_tools::truncate(text)),
                        None => Err("the turn ended without an answer".into()),
                    }
                }
                .boxed()
            };
        tasks
            .spawn_durable(&created, None, format!("cron-{}", created.id), build)
            .map_err(Self::memory)?;
        // What the runs leave is bounded: the tickets of the job, and in a
        // conversation dedicated to it the messages and the tickets of what
        // the bot started there. A shared conversation keeps its history. A
        // purge that fails is logged: the run is started all the same.
        let mut purged = vec![store.prune_tasks(conversation, cron::KIND, cron::PRUNE_TICKETS)];
        if dedicated {
            purged.push(store.prune_tasks(conversation, "ask", cron::PRUNE_TICKETS));
            purged.push(store.prune_tasks(conversation, "subagent", cron::PRUNE_TICKETS));
            purged.push(store.prune_messages(conversation, cron::PRUNE_MESSAGES));
        }
        for e in purged.into_iter().filter_map(Result::err) {
            eprintln!("cron job {id}: purge failed: {e}");
        }
        Ok(created)
    }

    /// Runs every due cron job and returns how many started. Called by the
    /// server watcher on each tick; a job that fails is logged and waits for
    /// its next occurrence.
    pub async fn run_due_crons(&self) -> Result<usize, ConfigError> {
        // An update is being put in place: what is due is left to the server
        // that comes next, which runs what may be caught up.
        if *lock(&self.folders) {
            return Ok(0);
        }
        let store = self.team.store()?;
        let jobs = store.cronjobs().map_err(Self::memory)?;
        let mut ran = 0;
        for job in cron::due(&jobs, cron::unix_now()) {
            match self.run_cron(&job.id).await {
                Ok(_) => ran += 1,
                Err(e) => {
                    eprintln!("cron job {} not run: {e}", job.id);
                    // Told on the page of the jobs until a run starts.
                    let at = job.next_run.unwrap_or_else(cron::unix_now);
                    if let Err(e) = store.set_cronjob_missed(&job.id, at, Some(&e.to_string())) {
                        eprintln!("cron job {}: failure not recorded: {e}", job.id);
                    }
                    // Not tried again at every tick: a job that cannot run
                    // (its bot retired, its conversation refused) waits for
                    // its next occurrence, and one whose schedule no longer
                    // occurs is never due again.
                    let next = cron::next_run(&job.schedule, Local::now()).ok();
                    if let Err(e) = store.set_cronjob_next_run(&job.id, next) {
                        eprintln!("cron job {}: next run not moved: {e}", job.id);
                    }
                }
            }
        }
        Ok(ran)
    }

    /// Stops the processes of what is about to be deleted.
    fn remove_processes(&self, doomed: Vec<Doomed>) -> Option<Removal> {
        self.processes().map(|p| p.remove(doomed))
    }

    fn memory(e: String) -> ConfigError {
        ConfigError::Memory(e)
    }

    /// Closes then erases a conversation.
    pub async fn delete_conversation(&self, id: i64) -> Result<(), ConfigError> {
        let _closed = self.close_for_deletion(vec![id]);
        let _processes = self.remove_processes(vec![Doomed::Conversation(id)]);
        let store = self.team.store()?;
        released(|| store.delete_conversation(id))
            .await
            .map_err(Self::memory)?;
        self.team.attachments.forget(id);
        Ok(())
    }

    /// Closes them: an interface told of it reopens at once, and would keep the
    /// conversation from being deleted.
    fn close_for_deletion(&self, ids: Vec<i64>) -> Deleting<'_> {
        lock(&self.deleting).extend(&ids);
        let mut open = lock(&self.open);
        ids.iter().for_each(|id| {
            open.remove(id);
            // The number may serve again.
            if let Some(tasks) = &self.team.tasks {
                tasks.forget(*id);
            }
        });
        Deleting { hub: self, ids }
    }

    /// Closes the conversation then changes its folder; `None` for the default.
    pub async fn set_folder(
        &self,
        id: i64,
        folder: Option<&str>,
    ) -> Result<Conversation, ConfigError> {
        // Checked before closing anything.
        let folder = self.team.in_folder(folder)?.folder_name();
        self.open.lock().unwrap().remove(&id);
        let store = self.team.store()?;
        released(|| store.set_folder(id, folder.as_deref()))
            .await
            .map_err(Self::memory)?;
        self.wait_on(id);
        self.conversation(id)
    }

    /// Closes the conversation then changes its `(provider, model)`; `None` for
    /// the bot's. The caller checks that the provider offers the model.
    pub async fn set_model(
        &self,
        id: i64,
        model: Option<(&str, &str)>,
    ) -> Result<Conversation, ConfigError> {
        self.open.lock().unwrap().remove(&id);
        let store = self.team.store()?;
        released(|| store.set_model(id, model))
            .await
            .map_err(Self::memory)?;
        self.wait_on(id);
        self.conversation(id)
    }

    /// Opens again a conversation that was closed while its goal waited for
    /// background work: nobody else would start the turn that reads the answer.
    fn wait_on(&self, id: i64) {
        let waits = |g: GoalState| g.phase == GoalPhase::Running && g.waiting;
        let goal = self.conversation(id).ok().and_then(|c| c.goal_state);
        if goal.is_some_and(waits) {
            // Refused now, it is opened with its next message.
            let _ = self.live(id);
        }
    }

    /// The conversation as the interfaces see it.
    pub fn conversation(&self, id: i64) -> Result<Conversation, ConfigError> {
        let conversation = self.team.store()?.conversation(id);
        conversation
            .map_err(Self::memory)?
            .map(|c| self.stated(c))
            .ok_or_else(|| Self::memory(not_found(id)))
    }

    /// Adds what an open conversation is doing.
    fn stated(&self, mut conversation: Conversation) -> Conversation {
        let open = lock(&self.open);
        conversation.state = open
            .get(&conversation.id)
            .filter(|live| !live.commands.is_closed())
            .map(|live| live.state());
        // The database only learns of the human's answer at the end of the
        // turn: for an open conversation, the live status knows better.
        if let Some(live) = open
            .get(&conversation.id)
            .filter(|live| !live.commands.is_closed())
        {
            conversation.awaiting_answer = lock(&live.status).awaiting_answer();
        }
        conversation
    }

    pub fn rename(&self, id: i64, title: &str) -> Result<Conversation, ConfigError> {
        let title: String = title
            .chars()
            .filter(|c| !c.is_control())
            .collect::<String>()
            .trim()
            .chars()
            .take(MAX_TITLE)
            .collect();
        if title.is_empty() {
            return Err(Self::memory(veloce_i18n::t!("core.hub.empty_title")));
        }
        self.team
            .store()?
            .rename(id, &title)
            .map_err(Self::memory)?;
        self.conversation(id)
    }

    /// Level of the next turns; `None` for the bot's.
    pub fn set_reasoning(
        &self,
        id: i64,
        reasoning: Option<Effort>,
    ) -> Result<Conversation, ConfigError> {
        self.team
            .store()?
            .set_reasoning(id, reasoning)
            .map_err(Self::memory)?;
        self.conversation(id)
    }

    /// Copilot mode of the next steps, even of a turn under way. Turning it on
    /// turns plan mode off, without erasing the plan, and pauses a goal that
    /// runs.
    pub fn set_copilot(&self, id: i64, copilot: bool) -> Result<Conversation, ConfigError> {
        let store = self.team.store()?;
        store.set_copilot(id, copilot).map_err(Self::memory)?;
        let live = lock(&self.open).get(&id).cloned();
        if let Some(live) = &live {
            // Off first: the agent never reads both modes on.
            if copilot {
                live.plan.store(false, Ordering::SeqCst);
            }
            live.copilot.store(copilot, Ordering::SeqCst);
        }
        if copilot {
            Self::pause_goal(store, live.as_deref(), id, GoalReason::Copilot);
        }
        self.conversation(id)
    }

    /// Pauses the goal of `id` if one runs: a mode that excludes it was turned
    /// on. The turn under way ends by itself.
    fn pause_goal(store: &veloce_memory::Store, live: Option<&Live>, id: i64, reason: GoalReason) {
        let paused = store.change_goal_state(id, |state| match state {
            Some(mut g) if g.phase == GoalPhase::Running => {
                g.phase = GoalPhase::Paused;
                g.reason = Some(reason);
                g.waiting = false;
                Ok(Some(g))
            }
            _ => Err("no goal runs".into()),
        });
        if let (Some(live), Ok(goal)) = (live, paused) {
            live.tell_goal(goal);
        }
    }

    /// Plan mode of the next steps, even of a turn under way. Turning it on
    /// turns copilot mode off; turning it on again erases the plan under way,
    /// and pauses a goal that runs.
    pub fn set_plan(&self, id: i64, plan: bool) -> Result<Conversation, ConfigError> {
        let store = self.team.store()?;
        let before = store.plan_state(id).map_err(Self::memory)?;
        store.set_plan(id, plan).map_err(Self::memory)?;
        let live = lock(&self.open).get(&id).cloned();
        if let Some(live) = &live {
            if plan {
                live.copilot.store(false, Ordering::SeqCst);
            }
            live.plan.store(plan, Ordering::SeqCst);
        }
        if before.is_some() && store.plan_state(id).map_err(Self::memory)?.is_none() {
            live.iter().for_each(|live| live.tell_plan(None));
            // A goal that carries out the plan has nothing left to carry out.
            // One already over leaves alone the turn that runs since.
            let mut ended = false;
            let stopped = store
                .change_goal_state(id, |state| match state {
                    Some(mut g)
                        if g.from_plan
                            && matches!(g.phase, GoalPhase::Running | GoalPhase::Paused) =>
                    {
                        g.phase = GoalPhase::Stopped;
                        g.reason = Some(GoalReason::Stop);
                        g.waiting = false;
                        ended = true;
                        Ok(Some(g))
                    }
                    other => Ok(other),
                })
                .map_err(Self::memory)?;
            if let (Some(live), true) = (&live, ended) {
                live.tell_goal(stopped);
                let _ = live.commands.try_send(Command::Cancel);
            }
        }
        if plan {
            // Another goal waits: its loop would go on instead of leaving the
            // plan to the human.
            Self::pause_goal(store, live.as_deref(), id, GoalReason::Plan);
        }
        self.conversation(id)
    }

    /// The human approves version `version` of the plan: it is carried out
    /// from now, with the usual rights, and the bot is told in the place of
    /// the human. Refused if that version is no longer the one proposed.
    pub async fn approve_plan(&self, id: i64, version: u32) -> Result<Conversation, ConfigError> {
        let (live, _) = self.live(id)?;
        if live.state() != ConversationState::Idle {
            return Err(Self::memory(veloce_i18n::t!("core.hub.plan_busy")));
        }
        let store = self.team.store()?;
        // Copilot mode stays on through an approval: plan mode is then off, and
        // must not come back if nothing starts.
        let copilot = self.conversation(id)?.copilot;
        let approved = store
            .change_plan_state(id, |state| match state {
                Some(p) if p.phase == PlanPhase::Proposed && p.version == version => {
                    Ok(Some(PlanState {
                        phase: PlanPhase::Approved,
                        ..p
                    }))
                }
                Some(_) => Err(veloce_i18n::t!("core.hub.plan_stale", version = version)),
                None => Err(veloce_i18n::t!("core.hub.plan_none")),
            })
            .map_err(Self::memory)?;
        let Some(approved) = approved else {
            return Err(Self::memory(veloce_i18n::t!("core.hub.plan_none")));
        };
        store.set_plan(id, false).map_err(Self::memory)?;
        live.plan.store(false, Ordering::SeqCst);
        live.tell_plan(Some(approved.clone()));
        // This message is the human's, and the model reads it as such.
        let text = format!("Plan approved: carry it out ({}).", approved.path);
        if let Err(e) = self.send(id, text, None).await {
            // Nothing started: the plan stays to approve.
            let back = PlanState {
                phase: PlanPhase::Proposed,
                ..approved
            };
            // The mode first: turning it on erases the plan.
            if !copilot {
                let _ = store.set_plan(id, true);
                live.plan.store(true, Ordering::SeqCst);
            }
            let _ = store.change_plan_state(id, |_| Ok(Some(back.clone())));
            live.tell_plan(Some(back));
            return Err(e);
        }
        self.conversation(id)
    }

    /// The human closes the plan the bot reported on: nothing is sent to the
    /// bot, and the plan is no longer mentioned to it. The file stays.
    pub fn finish_plan(&self, id: i64) -> Result<Conversation, ConfigError> {
        let store = self.team.store()?;
        store
            .change_plan_state(id, |state| match state {
                Some(p) if p.phase == PlanPhase::Reported => Ok(None),
                Some(_) => Err(veloce_i18n::t!("core.hub.plan_not_reported")),
                None => Err(veloce_i18n::t!("core.hub.plan_none")),
            })
            .map_err(Self::memory)?;
        if let Some(live) = lock(&self.open).get(&id) {
            live.tell_plan(None);
        }
        // One confirmation for both: the goal that reported with this plan.
        let closed = store
            .change_goal_state(id, |state| match state {
                Some(mut g) if g.from_plan && g.phase == GoalPhase::Reported => {
                    g.phase = GoalPhase::Done;
                    Ok(Some(g))
                }
                other => Ok(other),
            })
            .map_err(Self::memory)?;
        if let Some(live) = lock(&self.open).get(&id) {
            live.tell_goal(closed);
        }
        self.conversation(id)
    }

    /// The human gives the bot a goal: `objective` is sent as their message,
    /// and the server starts a new turn each time one ends, until the bot
    /// reports with `goal_done` or a limit is reached. Refused in plan mode or
    /// with a plan to review, while a turn runs, and while another goal is
    /// running or paused; one that is reported is replaced.
    ///
    /// With `plan_version`, the goal carries out the plan proposed in that
    /// version: it is approved and the goal starts in this one operation, and
    /// if either fails nothing is left half done. One report, `plan_done`, ends
    /// both.
    pub async fn start_goal(
        &self,
        id: i64,
        objective: String,
        max_turns: u32,
        cap_usd: Option<f64>,
        max_minutes: Option<u32>,
        plan_version: Option<u32>,
    ) -> Result<Conversation, ConfigError> {
        let limits = GoalLimits {
            max_turns,
            cap_usd,
            max_minutes,
        };
        self.start_goal_with(id, objective, Vec::new(), limits, plan_version)
            .await
    }

    /// [`Self::start_goal`] with uploaded files, sent with the objective.
    pub async fn start_goal_with(
        &self,
        id: i64,
        objective: String,
        attachments: Vec<String>,
        limits: GoalLimits,
        plan_version: Option<u32>,
    ) -> Result<Conversation, ConfigError> {
        let GoalLimits {
            max_turns,
            cap_usd,
            max_minutes,
        } = limits;
        let objective = objective.trim().to_owned();
        let refuse = |message: String| Err(Self::memory(message));
        if objective.is_empty() {
            return refuse(veloce_i18n::t!("core.hub.goal_empty"));
        }
        if objective.chars().count() > goal::MAX_OBJECTIVE {
            return refuse(veloce_i18n::t!(
                "core.hub.goal_long",
                max = goal::MAX_OBJECTIVE
            ));
        }
        if !(1..=goal::MAX_TURNS).contains(&max_turns) {
            return refuse(veloce_i18n::t!(
                "core.hub.goal_turns",
                max = goal::MAX_TURNS
            ));
        }
        let cap_microusd = match cap_usd {
            Some(cap) => match crate::limits::microusd(cap).filter(|m| *m > 0) {
                Some(micro) => Some(micro),
                None => return refuse(veloce_i18n::t!("core.hub.goal_cap")),
            },
            None => None,
        };
        if max_minutes.is_some_and(|m| !(goal::MIN_MINUTES..=goal::MAX_MINUTES).contains(&m)) {
            return refuse(veloce_i18n::t!(
                "core.hub.goal_minutes",
                min = goal::MIN_MINUTES,
                max = goal::MAX_MINUTES
            ));
        }
        let (live, conversation) = self.live(id)?;
        if conversation.copilot {
            return refuse(veloce_i18n::t!("core.hub.goal_copilot"));
        }
        match plan_version {
            Some(version) => match &conversation.plan_state {
                Some(p) if p.phase == PlanPhase::Proposed && p.version == version => {}
                Some(_) => {
                    return refuse(veloce_i18n::t!("core.hub.plan_stale", version = version));
                }
                None => return refuse(veloce_i18n::t!("core.hub.plan_none")),
            },
            None => {
                if conversation.plan
                    || conversation
                        .plan_state
                        .as_ref()
                        .is_some_and(|p| p.phase == PlanPhase::Proposed)
                {
                    return refuse(veloce_i18n::t!("core.hub.goal_plan"));
                }
            }
        }
        if live.state() != ConversationState::Idle {
            return refuse(veloce_i18n::t!("core.hub.goal_busy"));
        }
        let store = self.team.store()?;
        let fresh = GoalState {
            objective: objective.clone(),
            phase: GoalPhase::Running,
            reason: None,
            turn: 0,
            max_turns,
            cap_microusd,
            spent_microusd: 0,
            priced_calls: 0,
            unpriced_calls: 0,
            cost_partial: false,
            max_minutes,
            started_ms: now_ms(),
            elapsed_ms: 0,
            report: None,
            errors: 0,
            idle_turns: 0,
            from_plan: plan_version.is_some(),
            note: None,
            waiting: false,
        };
        let before = store
            .change_goal_state(id, |current| match current {
                Some(g) if matches!(g.phase, GoalPhase::Running | GoalPhase::Paused) => {
                    Err(veloce_i18n::t!("core.hub.goal_exists"))
                }
                other => {
                    // The old card goes; its turns stay in the history.
                    drop(other);
                    Ok(Some(fresh.clone()))
                }
            })
            .map_err(Self::memory)?;
        // The plan is approved with the goal: the same state as `approve_plan`.
        let approved = match plan_version {
            Some(version) => {
                let approved = store
                    .change_plan_state(id, |state| match state {
                        Some(p) if p.phase == PlanPhase::Proposed && p.version == version => {
                            Ok(Some(PlanState {
                                phase: PlanPhase::Approved,
                                ..p
                            }))
                        }
                        Some(_) => Err(veloce_i18n::t!("core.hub.plan_stale", version = version)),
                        None => Err(veloce_i18n::t!("core.hub.plan_none")),
                    })
                    .map_err(Self::memory);
                match approved {
                    Ok(Some(a)) => Some(a),
                    other => {
                        let _ =
                            store.change_goal_state(id, |_| Ok(conversation.goal_state.clone()));
                        return Err(other.err().unwrap_or_else(|| {
                            Self::memory(veloce_i18n::t!("core.hub.plan_none"))
                        }));
                    }
                }
            }
            None => None,
        };
        if let Some(a) = &approved {
            let _ = store.set_plan(id, false);
            live.plan.store(false, Ordering::SeqCst);
            live.tell_plan(Some(a.clone()));
        }
        // The plan of the reported goal it takes the place of ends with it, or
        // the bot would be told to carry out both.
        let replaced = conversation.goal_state.as_ref();
        let ended = approved.is_none()
            && conversation.plan_state.is_some()
            && replaced.is_some_and(|g| g.from_plan && g.phase == GoalPhase::Reported);
        if ended {
            let _ = store.change_plan_state(id, |_| Ok(None));
            live.tell_plan(None);
        }
        live.tell_goal(before);
        if let Err(e) = self.send_with(id, objective, None, attachments).await {
            // Nothing started: no goal, and the plan stays to approve.
            let _ = store.change_goal_state(id, |_| Ok(conversation.goal_state.clone()));
            live.tell_goal(conversation.goal_state);
            if ended {
                let _ = store.change_plan_state(id, |_| Ok(conversation.plan_state.clone()));
                live.tell_plan(conversation.plan_state);
            }
            if let Some(a) = approved {
                let back = PlanState {
                    phase: PlanPhase::Proposed,
                    ..a
                };
                // The mode first: turning it on erases the plan.
                let _ = store.set_plan(id, true);
                let _ = store.change_plan_state(id, |_| Ok(Some(back.clone())));
                live.plan.store(true, Ordering::SeqCst);
                live.tell_plan(Some(back));
            }
            return Err(e);
        }
        self.conversation(id)
    }

    /// The human stops the goal, running or paused. A turn under way is
    /// cancelled, as with Stop.
    pub async fn stop_goal(&self, id: i64) -> Result<Conversation, ConfigError> {
        let (live, _) = self.live(id)?;
        let stopped = self
            .team
            .store()?
            .change_goal_state(id, |state| match state {
                Some(mut g) if matches!(g.phase, GoalPhase::Running | GoalPhase::Paused) => {
                    g.phase = GoalPhase::Stopped;
                    g.reason = Some(GoalReason::Stop);
                    g.waiting = false;
                    Ok(Some(g))
                }
                Some(_) => Err(veloce_i18n::t!("core.hub.goal_not_active")),
                None => Err(veloce_i18n::t!("core.hub.goal_none")),
            })
            .map_err(Self::memory)?;
        live.tell_goal(stopped);
        // Even if it seems idle: background work may just have started a turn.
        // Without one, it does nothing.
        let _ = live.commands.send(Command::Cancel).await;
        self.conversation(id)
    }

    /// The human starts again the goal that paused, stopped or was reported: a
    /// new turn starts at once, with more turns or time if they were used up.
    /// Refused once the spending cap is reached, in plan mode or with a plan to
    /// review. The plan a goal carries out goes back under way with it, and if
    /// either cannot, neither changes.
    pub async fn resume_goal(&self, id: i64) -> Result<Conversation, ConfigError> {
        let (live, _) = self.live(id)?;
        let refuse = |message: String| Err(Self::memory(message));
        if live.state() != ConversationState::Idle {
            return refuse(veloce_i18n::t!("core.hub.goal_busy"));
        }
        let room = live
            .commands
            .reserve()
            .await
            .map_err(|_| Self::memory(veloce_i18n::t!("core.hub.conversation_stopped")))?;
        let closed = lock(&self.folders);
        if *closed {
            return refuse(veloce_i18n::t!("core.hub.updating"));
        }
        // Again, under the lock that counts the turns: a message may have
        // started one since.
        if live.state() != ConversationState::Idle {
            return refuse(veloce_i18n::t!("core.hub.goal_busy"));
        }
        let conversation = self.conversation(id)?;
        let proposed = |p: &PlanState| p.phase == PlanPhase::Proposed;
        if conversation.copilot {
            return refuse(veloce_i18n::t!("core.hub.goal_copilot"));
        }
        if conversation.plan || conversation.plan_state.as_ref().is_some_and(proposed) {
            return refuse(veloce_i18n::t!("core.hub.goal_plan"));
        }
        let store = self.team.store()?;
        let mut before = None;
        let resumed = store
            .change_goal_state(id, |state| {
                before = state.clone();
                match state {
                    Some(g) if matches!(g.phase, GoalPhase::Running | GoalPhase::Done) => {
                        Err(veloce_i18n::t!("core.hub.goal_not_paused"))
                    }
                    Some(g) if goal::cap_reached(&g) => {
                        Err(veloce_i18n::t!("core.hub.goal_cap_reached"))
                    }
                    Some(mut g) => {
                        goal::run_again(&mut g);
                        (g.report, g.note) = (None, None);
                        Ok(Some(g))
                    }
                    None => Err(veloce_i18n::t!("core.hub.goal_none")),
                }
            })
            .map_err(Self::memory)?;
        if resumed.as_ref().is_some_and(|g| g.from_plan) {
            let plan = store.change_plan_state(id, |state| match state {
                Some(p) if p.phase != PlanPhase::Proposed => Ok(Some(PlanState {
                    phase: PlanPhase::Approved,
                    ..p
                })),
                Some(_) => Err(veloce_i18n::t!("core.hub.goal_plan")),
                None => Err(veloce_i18n::t!("core.hub.plan_none")),
            });
            match plan {
                Ok(plan) if plan != conversation.plan_state => live.tell_plan(plan),
                Ok(_) => {}
                Err(e) => {
                    // Nothing was told: the goal stays as it was.
                    let _ = store.change_goal_state(id, |_| Ok(before));
                    return refuse(e);
                }
            }
        }
        // Questions left without an answer do not hold the loop anymore.
        live.update(|s| s.awaiting = false);
        // The conversation is not idle from now: the session starts the turn.
        live.tell_goal(resumed);
        room.send(Command::GoalResume);
        drop(closed);
        self.conversation(id)
    }

    /// The human confirms that the goal the bot reported is reached. Nothing
    /// is sent to the bot.
    pub fn close_goal(&self, id: i64) -> Result<Conversation, ConfigError> {
        let store = self.team.store()?;
        let closed = store
            .change_goal_state(id, |state| match state {
                Some(mut g) if g.phase == GoalPhase::Reported => {
                    g.phase = GoalPhase::Done;
                    Ok(Some(g))
                }
                Some(_) => Err(veloce_i18n::t!("core.hub.goal_not_reported")),
                None => Err(veloce_i18n::t!("core.hub.goal_none")),
            })
            .map_err(Self::memory)?;
        // Confirmed once: its plan is closed too, even without a report of its
        // own (the human wrote after it, or the goal ended without `plan_done`).
        if closed.as_ref().is_some_and(|g| g.from_plan) {
            let plan = store
                .change_plan_state(id, |state| match state {
                    Some(p) if p.phase != PlanPhase::Proposed => Ok(None),
                    other => Ok(other),
                })
                .map_err(Self::memory)?;
            if plan.is_none()
                && let Some(live) = lock(&self.open).get(&id)
            {
                live.tell_plan(None);
            }
        }
        if let Some(live) = lock(&self.open).get(&id) {
            live.tell_goal(closed);
        }
        self.conversation(id)
    }

    /// A server that starts again: the goals that were running wait for the
    /// human, who resumes them. Called once, before any conversation opens.
    pub fn pause_goals(&self) -> Result<Vec<i64>, ConfigError> {
        self.team
            .store()?
            .pause_running_goals()
            .map_err(Self::memory)
    }

    /// Changes of state of the open conversations.
    pub fn watch(&self) -> broadcast::Receiver<Activity> {
        self.activity.subscribe()
    }

    /// The conversations that turned unread or were read, by number: tell the
    /// interfaces with [`Hub::conversation`].
    pub fn watch_conversations(&self) -> broadcast::Receiver<i64> {
        self.changes.subscribe()
    }

    /// The human read the conversation, on any device: it is no longer unread.
    pub fn read(&self, id: i64) -> Result<Conversation, ConfigError> {
        if self.team.store()?.mark_read(id).map_err(Self::memory)? {
            // Nobody listening is not an error.
            let _ = self.changes.send(id);
        }
        self.conversation(id)
    }

    /// Summaries of what the open conversations do, for the overview. A
    /// change is sent at most twice a second per conversation, unless it
    /// cannot wait; the last one is never lost.
    pub fn watch_pulses(&self) -> broadcast::Receiver<Pulse> {
        self.pulses.subscribe()
    }

    /// Permissions asked and turns ended, in any conversation.
    pub fn notices(&self) -> broadcast::Receiver<Notice> {
        self.notices.subscribe()
    }

    /// State of every open conversation.
    pub fn activity(&self) -> Vec<Activity> {
        let mut all: Vec<Activity> = lock(&self.open)
            .values()
            .filter(|live| !live.commands.is_closed())
            .map(|live| {
                let status = lock(&live.status);
                Activity {
                    conversation: live.id,
                    state: status.state(),
                    awaiting_answer: status.awaiting_answer(),
                    goal: status.goal,
                }
            })
            .collect();
        all.sort_by_key(|a| a.conversation);
        all
    }

    /// The pulse of every open conversation.
    pub fn pulses(&self) -> Vec<Pulse> {
        let mut all: Vec<Pulse> = lock(&self.open)
            .values()
            .filter(|live| !live.commands.is_closed())
            .map(|live| lock(&live.status).pulse(live.id, &live.bot))
            .collect();
        all.sort_by_key(|p| p.conversation);
        all
    }

    /// Refuses new turns from now on if nothing is working, else says what is.
    /// Looking and closing are one step: [`Self::send_with`] takes the same
    /// lock. For a restart of the server.
    pub fn close(self: &Arc<Self>) -> Result<Closed, Vec<Activity>> {
        let mut closed = lock(&self.folders);
        let mut busy = self.activity();
        busy.retain(|a| a.state != ConversationState::Idle);
        if !busy.is_empty() {
            return Err(busy);
        }
        *closed = true;
        Ok(Closed(self.clone()))
    }

    /// Where the tools of a conversation in `folder` work.
    fn workspace(&self, folder: Option<&str>) -> Result<PathBuf, ConfigError> {
        let team = self.team.in_folder(folder)?;
        match &team.folder {
            Some(folder) => Ok(folder.clone()),
            None => team.config()?.default_folder(),
        }
    }

    /// Reverts `write` and `edit` of the last turn of this conversation that
    /// wrote: conversations may share a folder. Files changed since are left.
    /// Refused while a turn of this server runs there.
    pub fn undo(&self, id: i64) -> Result<Undone, ConfigError> {
        let conversation = self.conversation(id)?;
        let workspace = self.workspace(conversation.folder.as_deref())?;
        let closed = lock(&self.folders);
        if *closed {
            return Err(Self::memory(veloce_i18n::t!("core.hub.updating")));
        }
        let busy: Vec<Option<String>> = lock(&self.open)
            .values()
            .filter(|live| live.state() != ConversationState::Idle)
            .map(|live| live.folder.clone())
            .collect();
        let here = |folder: &Option<String>| {
            self.workspace(folder.as_deref())
                .is_ok_and(|w| w == workspace)
        };
        if busy.iter().any(here) {
            return Err(Self::memory(veloce_i18n::t!("core.hub.undo_running")));
        }
        // Every turn of a conversation has its model calls in the ledger.
        let turns: HashSet<String> = self
            .usage()?
            .into_iter()
            .filter(|row| row.conversation == Some(id))
            .map(|row| row.turn)
            .collect();
        let undone = Checkpoints::new(&self.team.global, &workspace)
            .undo_where(|turn| turns.contains(turn))
            .map_err(|e| Self::memory(e.to_string()))?
            .unwrap_or_default();
        let shown = |paths: Vec<PathBuf>| paths.iter().map(|p| p.display().to_string()).collect();
        Ok(Undone {
            restored: shown(undone.restored),
            skipped: shown(undone.skipped.into_iter().map(|s| s.path).collect()),
        })
    }

    pub async fn delete_bot(&self, name: &str, data: bool) -> Result<Vec<String>, ConfigError> {
        let store = self.team.store()?;
        let involved = if data {
            store.conversations_involving(name)
        } else {
            let all = store.conversations();
            all.map(|all| all.iter().filter(|c| c.bot == name).map(|c| c.id).collect())
        };
        // Its own conversations go with its data.
        let mut doomed = vec![Doomed::Bot(name.to_owned())];
        if data {
            let all = store.conversations().map_err(Self::memory)?;
            let own = all.iter().filter(|c| c.bot == name);
            doomed.extend(own.map(|c| Doomed::Conversation(c.id)));
        }
        let _closed =
            self.close_for_deletion(involved.map_err(Self::memory)?.into_iter().collect());
        let _processes = self.remove_processes(doomed);
        let files = &self.team.attachments;
        released(|| crate::data::delete_bot(&self.team.global, None, store, name, data, files))
            .await
            .map_err(Self::memory)
    }

    pub fn bots(&self) -> Result<Vec<String>, ConfigError> {
        Ok(self.team.config()?.bots.into_keys().collect())
    }

    /// The bots left out because their file does not read, and why.
    pub fn broken_bots(&self) -> Result<BTreeMap<String, String>, ConfigError> {
        Ok(self.team.config()?.broken)
    }

    pub fn conversations(&self) -> Result<Vec<Conversation>, ConfigError> {
        let all = self.team.store()?.conversations().map_err(Self::memory)?;
        Ok(all.into_iter().map(|c| self.stated(c)).collect())
    }

    /// The providers that conversations chose over that of their bot.
    pub fn chosen_providers(&self) -> Result<Vec<String>, ConfigError> {
        self.team.store()?.chosen_providers().map_err(Self::memory)
    }

    /// Every recorded model call.
    pub fn usage(&self) -> Result<Vec<UsageRow>, ConfigError> {
        self.team.store()?.usage().map_err(Self::memory)
    }

    pub fn create(&self, bot: &str, folder: Option<&str>) -> Result<Conversation, ConfigError> {
        if let Some(folder) = folder {
            self.team.create_missing(folder, bot)?;
        }
        let team = self.team.in_folder(folder)?;
        team.config()?.bot(bot)?;
        let created = team.conversation(bot, true)?;
        self.conversation(created.id)
    }

    fn live(&self, id: i64) -> Result<(Arc<Live>, Conversation), ConfigError> {
        let conversation = self
            .team
            .store()?
            .conversation(id)
            .map_err(Self::memory)?
            .ok_or_else(|| Self::memory(not_found(id)))?;
        let mut open = self.open.lock().unwrap();
        if lock(&self.deleting).contains(&id) {
            return Err(Self::memory(not_found(id)));
        }
        if let Some(live) = open.get(&id)
            && !live.commands.is_closed()
        {
            return Ok((live.clone(), conversation));
        }
        let team = self.team.in_folder(conversation.folder.as_deref())?;
        let session = Session::resume(team, &conversation)?;
        let marks = session.marks();
        let plan = session.plan();
        let copilot = session.copilot();
        let goal = conversation.goal_state.as_ref().map(|g| g.phase);
        let Handle { commands, events } = session.spawn();
        let live = Arc::new(Live {
            id,
            bot: conversation.bot.clone(),
            notices: self.notices.clone(),
            folder: conversation.folder.clone(),
            commands,
            events: broadcast::channel(1024).0,
            status: Mutex::new(Status {
                awaiting: conversation.awaiting_answer,
                told_awaiting: conversation.awaiting_answer,
                goal,
                goal_waiting: conversation.goal_state.as_ref().is_some_and(|g| g.waiting),
                told_goal: goal,
                pulse: Tracker::new(conversation.plan_state.as_ref().map(|p| p.phase)),
                tasks: self.team.tasks.clone(),
                ..Status::default()
            }),
            marks,
            plan,
            copilot,
            plan_told: AtomicBool::new(false),
            goal_told: AtomicBool::new(false),
            activity: self.activity.clone(),
            pulses: self.pulses.clone(),
            changes: self.changes.clone(),
            team: self.team.clone(),
        });
        tokio::spawn(forward(Arc::downgrade(&live), events));
        // A ticket that changes republishes the pulse of the conversation.
        if let Some(tasks) = &self.team.tasks {
            let mut changes = tasks.subscribe();
            let weak = Arc::downgrade(&live);
            tokio::spawn(async move {
                loop {
                    match changes.recv().await {
                        Ok(change) if change.conversation == id => {
                            let Some(live) = weak.upgrade() else {
                                return;
                            };
                            if change.answered {
                                live.unread();
                            }
                            live.update(|_| ());
                            live.arm();
                        }
                        Ok(_) => {}
                        Err(broadcast::error::RecvError::Lagged(_)) => {}
                        Err(broadcast::error::RecvError::Closed) => return,
                    }
                }
            });
        }
        open.insert(id, live.clone());
        Ok((live, conversation))
    }

    pub fn open(&self, id: i64) -> Result<Opened, ConfigError> {
        let (live, mut conversation) = self.live(id)?;
        let store = self.team.store()?;
        // Held until the history is read: no turn can leave the journal meanwhile.
        let status = lock(&live.status);
        let events = live.events.subscribe();
        let (summary, saved) = store.load(&chat_key(id)).map_err(Self::memory)?;
        // Read after the history: a turn stored in it has its mark by now.
        let mark = lock(&live.marks).front().copied();
        let replay = status.journal.events();
        // Under the same lock: a turn is stored with its traces or not at all.
        let all = store.traces(&chat_key(id)).map_err(Self::memory)?;
        let kept = store.notes(&chat_key(id)).map_err(Self::memory)?;
        let mut started: Vec<(String, u64)> = status
            .spans
            .iter()
            .map(|(c, (from, _))| (c.clone(), *from))
            .collect();
        started.sort();
        conversation.state = Some(status.state());
        drop(status);
        let saved: Vec<(i64, Message)> = saved
            .into_iter()
            .filter(|(id, _)| mark.is_none_or(|mark| *id <= mark))
            .collect();
        // A note whose message is gone (summarized, undone) is left out.
        let notes = kept
            .into_iter()
            .filter_map(|(anchor, event)| {
                let message = saved.iter().position(|(id, _)| *id == anchor)?;
                Some(Note { message, event })
            })
            .collect();
        let mut history: Vec<Message> = saved.into_iter().map(|(_, m)| m).collect();
        self.team.attachments.show(&mut history);
        let asked: HashSet<&str> = history
            .iter()
            .flat_map(|m| &m.content)
            .filter_map(|part| match part {
                ContentPart::ToolCall(call) => Some(call.id.as_str()),
                _ => None,
            })
            .collect();
        let traces = all
            .into_iter()
            .filter(|t| asked.contains(t.call_id.as_str()))
            .collect();
        Ok(Opened {
            conversation,
            summary,
            history,
            events,
            replay,
            traces,
            notes,
            started,
        })
    }

    /// `reasoning` overrides the level for this turn only; without it, the
    /// conversation's applies, then the bot's.
    pub async fn send(
        &self,
        id: i64,
        text: String,
        reasoning: Option<Effort>,
    ) -> Result<(), ConfigError> {
        self.send_with(id, text, reasoning, Vec::new()).await
    }

    /// [`Self::send`] with uploaded files.
    pub async fn send_with(
        &self,
        id: i64,
        text: String,
        reasoning: Option<Effort>,
        attachments: Vec<String>,
    ) -> Result<(), ConfigError> {
        self.dispatch(id, text, reasoning, attachments, None, false)
            .await
    }

    /// [`Self::send_with`] for a message the human said out loud: the bot
    /// knows it, and that its reply is read to them.
    pub async fn say(
        &self,
        id: i64,
        text: String,
        reasoning: Option<Effort>,
        attachments: Vec<String>,
    ) -> Result<(), ConfigError> {
        self.dispatch(id, text, reasoning, attachments, None, true)
            .await
    }

    /// The human answers the series of `ask_user` `call_id`, as their next
    /// message. Refused if the series is unknown, no longer waiting (answered
    /// from another window, or a message came after it), if a turn is running,
    /// or if the replies do not fit the questions.
    pub async fn answer_questions(
        &self,
        id: i64,
        call_id: String,
        replies: Vec<Reply>,
        reasoning: Option<Effort>,
    ) -> Result<(), ConfigError> {
        self.dispatch(
            id,
            String::new(),
            reasoning,
            Vec::new(),
            Some((call_id, replies)),
            false,
        )
        .await
    }

    async fn dispatch(
        &self,
        id: i64,
        mut text: String,
        reasoning: Option<Effort>,
        attachments: Vec<String>,
        mut replies: Option<(String, Vec<Reply>)>,
        spoken: bool,
    ) -> Result<(), ConfigError> {
        let (live, conversation) = self.live(id)?;
        let reasoning = reasoning.or(conversation.reasoning);
        // Reserved first: a caller that gives up must not leave a turn counted.
        let room = live
            .commands
            .reserve()
            .await
            .map_err(|_| Self::memory(veloce_i18n::t!("core.hub.conversation_stopped")))?;
        // The other windows see what was written.
        let files = attachments
            .iter()
            .filter_map(|id| Some(self.team.attachments.get(id)?.0))
            .collect();
        let shown_files = files;
        let closed = lock(&self.folders);
        // Refused before the turn is counted, kept or shown.
        if *closed {
            return Err(Self::memory(veloce_i18n::t!("core.hub.updating")));
        }
        // Checked under the lock that counts the turn: of two windows that
        // answer at once, the second finds a turn running.
        if let Some((call_id, replies)) = &replies {
            text = self.checked_replies(id, &live, call_id, replies)?;
        }
        let shown = Event::UserMessage {
            text: text.clone(),
            attachments: shown_files,
            call_id: replies.as_ref().map(|(call_id, _)| call_id.clone()),
            replies: replies.as_ref().map(|(_, r)| r.clone()).unwrap_or_default(),
            spoken,
        };
        // The human answers a report: the plan is back under way.
        if conversation
            .plan_state
            .as_ref()
            .is_some_and(|p| p.phase == PlanPhase::Reported)
        {
            let store = self.team.store()?;
            let back = store.change_plan_state(id, |state| {
                Ok(state.map(|mut p| {
                    if p.phase == PlanPhase::Reported {
                        p.phase = PlanPhase::Approved;
                    }
                    p
                }))
            });
            live.tell_plan(back.map_err(Self::memory)?);
        }
        // What the goal waited for may be in this message: it is back under way.
        // Not once its cap is reached, where no model call could start.
        // Nor in plan or copilot mode, where a goal does not run.
        if !conversation.plan
            && !conversation.copilot
            && conversation.goal_state.as_ref().is_some_and(goal::held)
        {
            let store = self.team.store()?;
            let back = store.change_goal_state(id, |state| {
                Ok(state.map(|mut g| {
                    if goal::held(&g) {
                        goal::run_again(&mut g);
                    }
                    g
                }))
            });
            live.tell_goal(back.map_err(Self::memory)?);
        }
        // Sent under the lock: the journal keeps the messages in their order.
        live.update(|s| {
            s.turns += 1;
            s.awaiting = false;
            s.journal.push(&shown);
            let _ = live.events.send(shown);
            room.send(match replies.take() {
                Some((call_id, replies)) => Command::Replies {
                    call_id,
                    replies,
                    text,
                    reasoning,
                },
                None if spoken => Command::Spoken {
                    text,
                    reasoning,
                    attachments,
                },
                None => Command::SendMessage {
                    text,
                    reasoning,
                    attachments,
                },
            });
        });
        Ok(())
    }

    /// The text the model will read of `replies`, if they answer the series
    /// `call_id`, which must be the one that waits.
    fn checked_replies(
        &self,
        id: i64,
        live: &Live,
        call_id: &str,
        replies: &[Reply],
    ) -> Result<String, ConfigError> {
        let refuse = |key: String| Err(Self::memory(key));
        if live.state() != ConversationState::Idle {
            return refuse(veloce_i18n::t!("core.hub.questions_busy"));
        }
        let (_, saved) = self
            .team
            .store()?
            .load(&chat_key(id))
            .map_err(Self::memory)?;
        let history: Vec<Message> = saved.into_iter().map(|(_, m)| m).collect();
        let Some(series) = questions::find(&history, call_id) else {
            return refuse(veloce_i18n::t!("core.hub.questions_unknown"));
        };
        match series.standing {
            Standing::Pending => {}
            Standing::Answered => return refuse(veloce_i18n::t!("core.hub.questions_answered")),
            Standing::Unanswered => return refuse(veloce_i18n::t!("core.hub.questions_stale")),
        }
        questions::check_replies(&series.questions, replies).map_err(|reason| {
            Self::memory(veloce_i18n::t!(
                "core.hub.questions_invalid",
                reason = reason
            ))
        })?;
        Ok(questions::readable(&series.questions, replies))
    }

    pub async fn cancel(&self, id: i64) -> Result<(), ConfigError> {
        let (live, _) = self.live(id)?;
        let _ = live.commands.send(Command::Cancel).await;
        Ok(())
    }

    /// The name of the tool a pending request is about (`mcp__github__create_issue`),
    /// or `None` if no such request waits. Read from what the server itself
    /// announced, never from the caller.
    pub fn pending_tool(&self, id: i64, call_id: &str) -> Option<String> {
        let live = self.open.lock().unwrap().get(&id).cloned()?;
        let status = lock(&live.status);
        match status.pending.iter().find(|(id, _)| id == call_id) {
            Some((_, Event::PermissionAsked { summary, .. })) => {
                summary.split(' ').next().map(str::to_owned)
            }
            _ => None,
        }
    }

    /// `false` if this request is no longer pending.
    pub async fn answer(&self, id: i64, call_id: String, allow: bool) -> Result<bool, ConfigError> {
        let (live, _) = self.live(id)?;
        Ok(live.answer(call_id, allow).await)
    }
}
