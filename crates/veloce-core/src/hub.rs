//! Open conversations, shared between several interfaces: this is what lets
//! two windows see the same thing.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use tokio::sync::{broadcast, mpsc};
use veloce_memory::{UsageRow, chat_key};
use veloce_policy::Checkpoints;
use veloce_proto::{
    Activity, Command, Conversation, ConversationState, Effort, Event, Message, Undone,
};

use crate::config::ConfigError;
use crate::session::{Handle, Session};
use crate::team::Team;

/// Without an answer within this delay, a permission request is refused.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(600);
/// Longest title, in characters.
const MAX_TITLE: usize = 200;

struct Live {
    id: i64,
    /// Folder of the conversation; it is closed when the folder changes.
    folder: Option<String>,
    commands: mpsc::Sender<Command>,
    events: broadcast::Sender<Event>,
    status: Mutex<Status>,
    activity: broadcast::Sender<Activity>,
}

#[derive(Default)]
struct Status {
    /// Messages sent whose turn has not ended.
    turns: usize,
    /// Pending request, given again to an interface that arrives.
    pending: Option<(String, Event)>,
    /// Tool calls asked by the models and without result, delegations included.
    calls: Vec<Event>,
    /// Background asks of the turn: what shows each one, its call first and
    /// its answer last once it came.
    asks: Vec<(String, Vec<Event>)>,
    /// Last state published.
    told: Option<ConversationState>,
}

impl Status {
    fn state(&self) -> ConversationState {
        if self.pending.is_some() {
            ConversationState::Permission
        } else if self.turns > 0 {
            ConversationState::Running
        } else {
            ConversationState::Idle
        }
    }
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
    /// The background asks of the turn (call, `ask_sent`, ticket, and its
    /// answer once it came), then
    /// the waiting permission request, preceded by the call it is about:
    /// without it, a window arriving now could not show what it approves.
    pub pending: Vec<Event>,
}

pub struct Hub {
    team: Team,
    open: Mutex<HashMap<i64, Arc<Live>>>,
    /// Never blocks: a subscriber too slow loses the oldest changes.
    activity: broadcast::Sender<Activity>,
    /// Held while a turn starts and while one is undone: never both at once.
    folders: Mutex<()>,
    /// Being deleted: not to be opened again meanwhile.
    deleting: Mutex<HashSet<i64>>,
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

/// The id of the tool call an event announces, delegations included.
fn requested(event: &Event) -> Option<&str> {
    match event {
        Event::ToolCallRequested { call, .. } => Some(&call.id),
        Event::Delegated { event, .. } => requested(event),
        _ => None,
    }
}

/// The id of the tool call an event gives the result of, delegations included.
fn ended(event: &Event) -> Option<&str> {
    match event {
        Event::ToolResult { call_id, .. } => Some(call_id),
        Event::Delegated { event, .. } => ended(event),
        _ => None,
    }
}

/// The innermost event, out of its delegations.
fn inner(event: &Event) -> &Event {
    match event {
        Event::Delegated { event, .. } => inner(event),
        _ => event,
    }
}

/// Whether the event comes from the bot called on by `call`, or one below it.
fn under(event: &Event, call: &str) -> bool {
    match event {
        Event::Delegated { call_id, event, .. } => {
            call_id.as_deref() == Some(call) || under(event, call)
        }
        _ => false,
    }
}

/// The call served by a consulted bot whose turn the event ends.
fn over(event: &Event) -> Option<&str> {
    let Event::Delegated { call_id, event, .. } = event else {
        return None;
    };
    if event.ends_turn() || matches!(**event, Event::Passed { .. }) {
        call_id.as_deref()
    } else {
        over(event)
    }
}

impl Status {
    /// Keeps what a window arriving now needs to show the background asks,
    /// answered ones included until the turn ends.
    fn follow(&mut self, event: &Event) {
        match inner(event) {
            Event::AskSent { call_id, .. } => {
                let call = self
                    .calls
                    .iter()
                    .find(|c| requested(c) == Some(call_id.as_str()));
                let shown = call.into_iter().chain([event]).cloned().collect();
                self.asks.push((call_id.clone(), shown));
            }
            // The ticket, before the answer if it came after it.
            Event::ToolResult { call_id, .. } => {
                if let Some((_, shown)) = self.asks.iter_mut().find(|(c, _)| c == call_id) {
                    let at = shown
                        .iter()
                        .position(|e| matches!(e, Event::AskAnswered { .. }))
                        .unwrap_or(shown.len());
                    shown.insert(at, event.clone());
                }
            }
            // Kept too: a window arriving before the end of the turn shows it.
            Event::AskAnswered { call_id, .. } => {
                if let Some((_, shown)) = self.asks.iter_mut().find(|(c, _)| c == call_id) {
                    shown.push(event.clone());
                }
            }
            _ => {}
        }
        // A bot that is done leaves none of its own asks.
        if let Some(call) = over(event) {
            self.asks
                .retain(|(_, shown)| !shown.iter().any(|e| under(e, call)));
        }
    }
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
        live.update(|s| s.follow(&event));
        if requested(&event).is_some() {
            live.update(|s| s.calls.push(event.clone()));
        }
        if let Some(call_id) = ended(&event) {
            live.update(|s| s.calls.retain(|c| requested(c) != Some(call_id)));
        }
        if let Some(call_id) = asked(&event) {
            let call_id = call_id.to_owned();
            let now = std::time::UNIX_EPOCH.elapsed().unwrap_or_default();
            event = dated(event, (now + ANSWER_TIMEOUT).as_secs());
            live.update(|s| s.pending = Some((call_id.clone(), event.clone())));
            let live = Arc::downgrade(&live);
            tokio::spawn(async move {
                tokio::time::sleep(ANSWER_TIMEOUT).await;
                if let Some(live) = live.upgrade() {
                    live.answer(call_id, false).await;
                }
            });
        }
        // These messages will not have a turn of their own.
        if let Event::Absorbed { count, .. } = event {
            live.update(|s| s.turns = s.turns.saturating_sub(count));
        }
        if event.ends_turn() || matches!(event, Event::Passed { .. }) {
            live.update(|s| {
                s.turns = s.turns.saturating_sub(1);
                s.pending = None;
                s.calls.clear();
                s.asks.clear();
            });
        }
        // Nobody listening is not an error.
        let _ = live.events.send(event);
    }
    // The session is gone: nothing runs anymore.
    if let Some(live) = live.upgrade() {
        live.update(|s| (s.turns, s.pending) = (0, None));
    }
}

impl Live {
    /// Changes the status, publishing the state if it is another one. The
    /// lock is held while publishing, so that changes arrive in order.
    fn update<T>(&self, change: impl FnOnce(&mut Status) -> T) -> T {
        let mut status = lock(&self.status);
        let done = change(&mut status);
        let state = status.state();
        if status.told.unwrap_or(ConversationState::Idle) != state {
            status.told = Some(state);
            self.publish(state);
        }
        done
    }

    fn publish(&self, state: ConversationState) {
        // Nobody subscribed is not an error.
        let _ = self.activity.send(Activity {
            conversation: self.id,
            state,
        });
    }

    fn state(&self) -> ConversationState {
        lock(&self.status).state()
    }

    /// Only forwards the answer to the current request.
    async fn answer(&self, call_id: String, allow: bool) -> bool {
        let matched = self.update(|s| s.pending.take_if(|(id, _)| *id == call_id).is_some());
        if matched {
            let answer = Command::Permission { call_id, allow };
            let _ = self.commands.send(answer).await;
        }
        matched
    }
}

/// A conversation closed while it was working is no longer doing anything.
impl Drop for Live {
    fn drop(&mut self) {
        let told = lock(&self.status).told;
        if told.is_some_and(|s| s != ConversationState::Idle) {
            self.publish(ConversationState::Idle);
        }
    }
}

impl Hub {
    /// `team` must have an open database.
    pub fn new(team: Team) -> Self {
        Self {
            team,
            open: Mutex::default(),
            activity: broadcast::channel(256).0,
            folders: Mutex::default(),
            deleting: Mutex::default(),
        }
    }

    /// What the hub was built from: global folder, database, default folder.
    pub fn team(&self) -> &Team {
        &self.team
    }

    fn memory(e: String) -> ConfigError {
        ConfigError::Memory(e)
    }

    /// Closes then erases a conversation.
    pub async fn delete_conversation(&self, id: i64) -> Result<(), ConfigError> {
        let _closed = self.close_for_deletion(vec![id]);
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
        self.conversation(id)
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

    /// Changes of state of the open conversations.
    pub fn watch(&self) -> broadcast::Receiver<Activity> {
        self.activity.subscribe()
    }

    /// State of every open conversation.
    pub fn activity(&self) -> Vec<Activity> {
        let mut all: Vec<Activity> = lock(&self.open)
            .values()
            .filter(|live| !live.commands.is_closed())
            .map(|live| Activity {
                conversation: live.id,
                state: live.state(),
            })
            .collect();
        all.sort_by_key(|a| a.conversation);
        all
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
        let _gate = lock(&self.folders);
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
            skipped: shown(undone.skipped),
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
        let _closed =
            self.close_for_deletion(involved.map_err(Self::memory)?.into_iter().collect());
        let files = &self.team.attachments;
        released(|| crate::data::delete_bot(&self.team.global, None, store, name, data, files))
            .await
            .map_err(Self::memory)
    }

    pub fn bots(&self) -> Result<Vec<String>, ConfigError> {
        Ok(self.team.config()?.bots.into_keys().collect())
    }

    pub fn conversations(&self) -> Result<Vec<Conversation>, ConfigError> {
        let all = self.team.store()?.conversations().map_err(Self::memory)?;
        Ok(all.into_iter().map(|c| self.stated(c)).collect())
    }

    /// Every recorded model call.
    pub fn usage(&self) -> Result<Vec<UsageRow>, ConfigError> {
        self.team.store()?.usage().map_err(Self::memory)
    }

    pub fn create(&self, bot: &str, folder: Option<&str>) -> Result<Conversation, ConfigError> {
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
        let Handle { commands, events } = Session::resume(team, &conversation)?.spawn();
        let live = Arc::new(Live {
            id,
            folder: conversation.folder.clone(),
            commands,
            events: broadcast::channel(1024).0,
            status: Mutex::default(),
            activity: self.activity.clone(),
        });
        tokio::spawn(forward(Arc::downgrade(&live), events));
        open.insert(id, live.clone());
        Ok((live, conversation))
    }

    pub fn open(&self, id: i64) -> Result<Opened, ConfigError> {
        let (live, conversation) = self.live(id)?;
        let events = live.events.subscribe();
        let (summary, saved) = self
            .team
            .store()?
            .load(&chat_key(id))
            .map_err(Self::memory)?;
        let pending = {
            let status = lock(&live.status);
            let asked = status.pending.as_ref();
            let call =
                asked.and_then(|(id, _)| status.calls.iter().find(|c| requested(c) == Some(id)));
            let background = status.asks.iter().flat_map(|(_, shown)| shown);
            background
                .chain(call)
                .chain(asked.map(|(_, event)| event))
                .cloned()
                .collect()
        };
        let mut history: Vec<Message> = saved.into_iter().map(|(_, m)| m).collect();
        self.team.attachments.show(&mut history);
        Ok(Opened {
            conversation: self.stated(conversation),
            summary,
            history,
            events,
            pending,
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
        let (live, conversation) = self.live(id)?;
        let reasoning = reasoning.or(conversation.reasoning);
        // Reserved first: a caller that gives up must not leave a turn counted.
        let room = live
            .commands
            .reserve()
            .await
            .map_err(|_| Self::memory(veloce_i18n::t!("core.hub.conversation_stopped")))?;
        {
            let _gate = lock(&self.folders);
            live.update(|s| s.turns += 1);
        }
        // The other windows see what was written.
        let files = attachments
            .iter()
            .filter_map(|id| Some(self.team.attachments.get(id)?.0))
            .collect();
        let _ = live.events.send(Event::UserMessage {
            text: text.clone(),
            attachments: files,
        });
        room.send(Command::SendMessage {
            text,
            reasoning,
            attachments,
        });
        Ok(())
    }

    pub async fn cancel(&self, id: i64) -> Result<(), ConfigError> {
        let (live, _) = self.live(id)?;
        let _ = live.commands.send(Command::Cancel).await;
        Ok(())
    }

    /// `false` if this request is no longer pending.
    pub async fn answer(&self, id: i64, call_id: String, allow: bool) -> Result<bool, ConfigError> {
        let (live, _) = self.live(id)?;
        Ok(live.answer(call_id, allow).await)
    }
}
