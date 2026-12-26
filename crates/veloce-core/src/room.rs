//! Room: several bots and humans, a single speaker at a time.

use std::collections::{BTreeMap, VecDeque};

use tokio::sync::mpsc;
use veloce_proto::{Command, Event};

use crate::agent::Agent;
use crate::config::{ConfigError, RoomMode, RoomSpec};
use crate::session::{Handle, Pending, drive};
use crate::team::{Link, Team};

const HUMAN: &str = "human";

pub struct Room {
    team: Team,
    spec: RoomSpec,
    link: Link,
    agents: BTreeMap<String, Agent>,
    /// (author, text).
    transcript: Vec<(String, String)>,
    /// Number of messages already read by each bot.
    read: BTreeMap<String, usize>,
    queue: VecDeque<String>,
    /// Consecutive turns without a message.
    silent: usize,
    /// Optional cap on bot turns per human message.
    max_turns: Option<usize>,
    turns: usize,
}

/// @mentioned bots, in room order.
fn mentions(text: &str, bots: &[String]) -> Vec<String> {
    let named: Vec<&str> = text
        .split('@')
        .skip(1)
        .map(|rest| {
            let end = rest
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
                .unwrap_or(rest.len());
            &rest[..end]
        })
        .collect();
    bots.iter()
        .filter(|b| named.contains(&b.as_str()))
        .cloned()
        .collect()
}

fn briefing(spec: &RoomSpec, name: &str) -> String {
    let others: Vec<&str> = spec
        .bots
        .iter()
        .map(String::as_str)
        .filter(|b| *b != name)
        .collect();
    let mut text = format!(
        "\nYou are in a room with: {}, {HUMAN}. Incoming messages start with their author; \
         do not prefix yours. Write @name to address someone. If you have nothing \
         useful to add, or the message is for someone else, call the `pass` tool \
         instead of writing anything.",
        others.join(", ")
    );
    if spec.mode == RoomMode::Orchestrated && spec.lead.as_deref() == Some(name) {
        text.push_str(" You lead: @mention who speaks next; mention nobody when the work is done.");
    }
    text
}

impl Room {
    pub fn new(team: Team, spec: RoomSpec) -> Result<Self, ConfigError> {
        let link = Link {
            members: spec.bots.clone(),
            ..Link::default()
        };
        let mut room = Self {
            team,
            spec,
            link,
            agents: BTreeMap::new(),
            transcript: Vec::new(),
            read: BTreeMap::new(),
            queue: VecDeque::new(),
            silent: 0,
            max_turns: None,
            turns: 0,
        };
        for name in room.spec.bots.clone() {
            let agent = room.build(&name)?;
            room.agents.insert(name, agent);
        }
        Ok(room)
    }

    /// Each bot resumes and keeps its view of the room `name`.
    pub fn remember(mut self, name: &str) -> Result<Self, ConfigError> {
        for agent in self.agents.values_mut() {
            agent.origin.room = Some(name.to_owned());
        }
        if let Some(store) = self.team.store.clone() {
            for (bot, agent) in &mut self.agents {
                let folder = self.team.folder_name().unwrap_or_default();
                let key = format!("room:{name}:{folder}:{bot}");
                agent.attach(store.clone(), key).map_err(|e| {
                    crate::config::attach_error(e, ConfigError::RoomBusy(name.to_owned()))
                })?;
            }
        }
        Ok(self)
    }

    pub fn max_turns(mut self, max: Option<usize>) -> Self {
        self.max_turns = max;
        self
    }

    fn build(&self, name: &str) -> Result<Agent, ConfigError> {
        let mut agent = self.team.build(name, &self.link, None, 0)?;
        agent.own_system = Some(agent.system.len());
        agent.system.push_str(&briefing(&self.spec, name));
        Ok(agent)
    }

    /// Applies the configuration changes made since the last turn.
    fn refresh(&mut self, name: &str) {
        match self.build(name) {
            Ok(fresh) => {
                if let Some(agent) = self.agents.get_mut(name) {
                    if agent.same_setup(&fresh) {
                        agent.guard = fresh.guard;
                        agent.pricing = fresh.pricing;
                    } else {
                        agent.reload(fresh);
                    }
                }
            }
            // A removed bot leaves the room; a file being edited is ignored.
            Err(ConfigError::UnknownBot(_)) => {
                self.agents.remove(name);
            }
            Err(_) => {}
        }
    }

    fn enqueue(&mut self, name: String) {
        if !self.queue.contains(&name) {
            self.queue.push_back(name);
        }
    }

    /// Adds a message and decides who will speak.
    fn post(&mut self, from: &str, text: String) {
        let mentioned: Vec<String> = mentions(&text, &self.spec.bots)
            .into_iter()
            .filter(|b| b != from)
            .collect();
        self.transcript.push((from.to_owned(), text));
        self.silent = 0;
        match self.spec.mode {
            RoomMode::Mention => mentioned.into_iter().for_each(|b| self.enqueue(b)),
            RoomMode::RoundRobin => {
                for bot in self.spec.bots.clone() {
                    self.enqueue(bot);
                }
            }
            RoomMode::Free => {
                // The mentioned ones go first.
                for bot in mentioned.into_iter().rev() {
                    self.queue.retain(|b| *b != bot);
                    self.queue.push_front(bot);
                }
                for bot in self.spec.bots.clone() {
                    if bot != from {
                        self.enqueue(bot);
                    }
                }
            }
            RoomMode::Orchestrated => {
                let lead = self.spec.lead.clone().unwrap_or_default();
                if from == HUMAN {
                    self.enqueue(lead);
                } else if from == lead {
                    mentioned.into_iter().for_each(|b| self.enqueue(b));
                }
            }
        }
    }

    /// What the bot has not read yet.
    fn input(&mut self, name: &str) -> String {
        let seen = self.read.insert(name.to_owned(), self.transcript.len());
        let mut lines: Vec<String> = self.transcript[seen.unwrap_or(0)..]
            .iter()
            .filter(|(from, _)| from != name)
            .map(|(from, text)| format!("{from}: {text}"))
            .collect();
        self.link.notes.lock().unwrap().retain(|note| {
            let mine = note.to == name;
            if mine {
                lines.push(format!("{} (private): {}", note.from, note.text));
            }
            !mine
        });
        if lines.is_empty() {
            "(your turn)".into()
        } else {
            lines.join("\n")
        }
    }

    fn after_turn(&mut self, speaker: String, text: String, errored: bool) {
        if text.is_empty() || errored {
            self.silent += 1;
        } else {
            self.post(&speaker, text);
        }
        let lead = self.spec.lead.as_ref() == Some(&speaker);
        match self.spec.mode {
            RoomMode::RoundRobin if self.silent >= self.spec.bots.len() => self.queue.clear(),
            RoomMode::RoundRobin => {
                self.queue.retain(|b| *b != speaker);
                self.queue.push_back(speaker.clone());
            }
            RoomMode::Orchestrated if !lead && self.queue.is_empty() => {
                if let Some(lead) = self.spec.lead.clone() {
                    self.enqueue(lead);
                }
            }
            _ => {}
        }
        // The recipient of a note goes first.
        let notes: Vec<String> = self
            .link
            .notes
            .lock()
            .unwrap()
            .iter()
            .filter(|n| n.from == speaker)
            .map(|n| n.to.clone())
            .collect();
        for to in notes.into_iter().rev() {
            self.queue.retain(|b| *b != to);
            self.queue.push_front(to);
        }
    }

    /// Starts the room on the current tokio runtime.
    pub fn spawn(self) -> Handle {
        let (handle, commands, events) = Handle::pair();
        tokio::spawn(self.run(commands, events));
        handle
    }

    async fn run(mut self, mut commands: mpsc::Receiver<Command>, events: mpsc::Sender<Event>) {
        let mut queued = VecDeque::new();
        let mut id = 0;
        let mut busy = false;
        loop {
            // Interventions received enter the room before the next speaker.
            while let Ok(command) = commands.try_recv() {
                queued.push_back(command);
            }
            while let Some(command) = queued.pop_front() {
                match command {
                    Command::SendMessage { text, .. } | Command::Spoken { text, .. } => {
                        self.turns = 0;
                        busy = true;
                        self.post(HUMAN, text);
                    }
                    Command::Cancel => self.queue.clear(),
                    // Rooms have no `ask_user`: no series to reply to.
                    Command::Permission { .. } | Command::Replies { .. } | Command::GoalResume => {}
                }
            }
            if self.max_turns.is_some_and(|max| self.turns >= max) {
                self.queue.clear();
            }
            let Some(speaker) = self.queue.pop_front() else {
                if busy {
                    busy = false;
                    if events.send(Event::Idle).await.is_err() {
                        return;
                    }
                }
                match commands.recv().await {
                    Some(command) => queued.push_back(command),
                    None => return,
                }
                continue;
            };

            self.refresh(&speaker);
            if !self.agents.contains_key(&speaker) {
                continue;
            }
            let input = self.input(&speaker);
            let Some(agent) = self.agents.get_mut(&speaker) else {
                continue;
            };
            id += 1;
            self.turns += 1;
            agent.begin(input, &[]);
            let pending = Pending::Queue(&mut queued);
            let Some(end) = drive(agent, id, &mut commands, &events, pending).await else {
                return;
            };
            let outcome = agent.finish();
            let cancelled = matches!(end, Event::Cancelled { .. });
            let errored = matches!(end, Event::Error { .. });
            for answered in outcome.answered {
                let _ = events.send(answered).await;
            }
            if let Some(message) = outcome.warning.clone() {
                let _ = events.send(Event::Warning { message }).await;
            }
            if events.send(end).await.is_err() {
                return;
            }
            if cancelled {
                if !outcome.text.is_empty() {
                    self.transcript.push((speaker, outcome.text));
                }
                self.queue.clear();
            } else {
                let text = if outcome.passed {
                    String::new()
                } else {
                    outcome.text
                };
                self.after_turn(speaker, text, errored);
            }
        }
    }
}
