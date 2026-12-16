//! Open conversations, shared between several interfaces: this is what lets
//! two windows see the same thing.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use tokio::sync::{broadcast, mpsc};
use veloce_memory::{UsageRow, chat_key};
use veloce_proto::{Command, Conversation, Effort, Event, Message};

use crate::config::ConfigError;
use crate::session::{Handle, Session};
use crate::team::Team;

/// Without an answer within this delay, a permission request is refused.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(600);

struct Live {
    commands: mpsc::Sender<Command>,
    events: broadcast::Sender<Event>,
    /// Pending request, given again to an interface that arrives.
    pending: Mutex<Option<(String, Event)>>,
}

/// What an interface receives when it opens a conversation.
pub struct Opened {
    pub conversation: Conversation,
    pub summary: Option<String>,
    pub history: Vec<Message>,
    pub events: broadcast::Receiver<Event>,
    pub pending: Option<Event>,
}

pub struct Hub {
    team: Team,
    open: Mutex<HashMap<i64, Arc<Live>>>,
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
            *inner = Box::new(dated(
                std::mem::replace(inner.as_mut(), Event::Idle),
                expires,
            ));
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
        if let Some(call_id) = asked(&event) {
            let call_id = call_id.to_owned();
            let now = std::time::UNIX_EPOCH.elapsed().unwrap_or_default();
            event = dated(event, (now + ANSWER_TIMEOUT).as_secs());
            *live.pending.lock().unwrap() = Some((call_id.clone(), event.clone()));
            let live = Arc::downgrade(&live);
            tokio::spawn(async move {
                tokio::time::sleep(ANSWER_TIMEOUT).await;
                if let Some(live) = live.upgrade() {
                    live.answer(call_id, false).await;
                }
            });
        }
        if event.ends_turn() {
            *live.pending.lock().unwrap() = None;
        }
        // Nobody listening is not an error.
        let _ = live.events.send(event);
    }
}

impl Live {
    /// Only forwards the answer to the current request.
    async fn answer(&self, call_id: String, allow: bool) -> bool {
        let matched = self
            .pending
            .lock()
            .unwrap()
            .take_if(|(id, _)| *id == call_id)
            .is_some();
        if matched {
            let answer = Command::Permission { call_id, allow };
            let _ = self.commands.send(answer).await;
        }
        matched
    }
}

impl Hub {
    /// `team` must have an open database.
    pub fn new(team: Team) -> Self {
        Self {
            team,
            open: Mutex::default(),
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
        self.open.lock().unwrap().remove(&id);
        let store = self.team.store()?;
        released(|| store.delete_conversation(id))
            .await
            .map_err(Self::memory)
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
        store
            .conversation(id)
            .map_err(Self::memory)?
            .ok_or_else(|| Self::memory(not_found(id)))
    }

    pub async fn delete_bot(&self, name: &str, data: bool) -> Result<Vec<String>, ConfigError> {
        let store = self.team.store()?;
        let involved = if data {
            store.conversations_involving(name)
        } else {
            let all = store.conversations();
            all.map(|all| all.iter().filter(|c| c.bot == name).map(|c| c.id).collect())
        };
        for id in involved.map_err(Self::memory)? {
            self.open.lock().unwrap().remove(&id);
        }
        released(|| crate::data::delete_bot(&self.team.global, None, store, name, data))
            .await
            .map_err(Self::memory)
    }

    pub fn bots(&self) -> Result<Vec<String>, ConfigError> {
        Ok(self.team.config()?.bots.into_keys().collect())
    }

    pub fn conversations(&self) -> Result<Vec<Conversation>, ConfigError> {
        self.team.store()?.conversations().map_err(Self::memory)
    }

    /// Every recorded model call.
    pub fn usage(&self) -> Result<Vec<UsageRow>, ConfigError> {
        self.team.store()?.usage().map_err(Self::memory)
    }

    pub fn create(&self, bot: &str, folder: Option<&str>) -> Result<Conversation, ConfigError> {
        let team = self.team.in_folder(folder)?;
        team.config()?.bot(bot)?;
        team.conversation(bot, true)
    }

    fn live(&self, id: i64) -> Result<(Arc<Live>, Conversation), ConfigError> {
        let conversation = self
            .team
            .store()?
            .conversation(id)
            .map_err(Self::memory)?
            .ok_or_else(|| Self::memory(not_found(id)))?;
        let mut open = self.open.lock().unwrap();
        if let Some(live) = open.get(&id)
            && !live.commands.is_closed()
        {
            return Ok((live.clone(), conversation));
        }
        let team = self.team.in_folder(conversation.folder.as_deref())?;
        let Handle { commands, events } = Session::resume(team, &conversation)?.spawn();
        let live = Arc::new(Live {
            commands,
            events: broadcast::channel(1024).0,
            pending: Mutex::default(),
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
        let pending = live.pending.lock().unwrap().as_ref().map(|p| p.1.clone());
        Ok(Opened {
            conversation,
            summary,
            history: saved.into_iter().map(|(_, m)| m).collect(),
            events,
            pending,
        })
    }

    /// `reasoning` overrides the level for this turn only.
    pub async fn send(
        &self,
        id: i64,
        text: String,
        reasoning: Option<Effort>,
    ) -> Result<(), ConfigError> {
        let (live, _) = self.live(id)?;
        // The other windows see what was written.
        let _ = live.events.send(Event::UserMessage { text: text.clone() });
        live.commands
            .send(Command::SendMessage { text, reasoning })
            .await
            .map_err(|_| Self::memory(veloce_i18n::t!("core.hub.conversation_stopped")))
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
