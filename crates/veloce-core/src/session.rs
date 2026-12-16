//! Une conversation avec un bot, pilotée par le protocole.

use std::sync::Arc;

use futures::StreamExt;
use tokio::sync::mpsc;
use veloce_proto::{BotSpec, Command, Event, Message, Role};
use veloce_providers::{Chunk, Provider, Request};

pub struct Session {
    bot: BotSpec,
    system: String,
    provider: Arc<dyn Provider>,
    history: Vec<Message>,
    next_id: u64,
}

/// Côté interface du transport in-process. Fermer `commands` arrête la session.
pub struct Handle {
    pub commands: mpsc::Sender<Command>,
    pub events: mpsc::Receiver<Event>,
}

/// Prompt système minimal : une ligne d'identité, puis la persona.
fn system_prompt(bot: &BotSpec, persona: &str) -> String {
    let mut system = format!("You are {}, a bot.", bot.name);
    if !persona.is_empty() {
        system.push('\n');
        system.push_str(persona);
    }
    system
}

impl Session {
    pub fn new(bot: BotSpec, persona: &str, provider: Arc<dyn Provider>) -> Self {
        let system = system_prompt(&bot, persona);
        Self {
            bot,
            system,
            provider,
            history: Vec::new(),
            next_id: 1,
        }
    }

    /// Démarre la session sur le runtime tokio courant.
    pub fn spawn(self) -> Handle {
        let (command_tx, command_rx) = mpsc::channel(16);
        let (event_tx, event_rx) = mpsc::channel(256);
        tokio::spawn(self.run(command_rx, event_tx));
        Handle {
            commands: command_tx,
            events: event_rx,
        }
    }

    async fn run(mut self, mut commands: mpsc::Receiver<Command>, events: mpsc::Sender<Event>) {
        let mut queued = std::collections::VecDeque::new();
        loop {
            let command = match queued.pop_front() {
                Some(command) => command,
                None => match commands.recv().await {
                    Some(command) => command,
                    None => return,
                },
            };
            // `Cancel` hors d'un tour : rien à interrompre.
            let Command::SendMessage { text } = command else {
                continue;
            };

            let id = self.next_id;
            self.next_id += 1;
            self.history.push(Message::text(Role::User, text));
            let mut reply = String::new();

            let cancelled = {
                let turn = self.turn(id, &mut reply, &events);
                tokio::pin!(turn);
                loop {
                    tokio::select! {
                        end = &mut turn => break Err(end),
                        command = commands.recv() => match command {
                            Some(Command::Cancel) => break Ok(()),
                            Some(other) => queued.push_back(other),
                            None => return,
                        },
                    }
                }
            };
            let end = match cancelled {
                Ok(()) => Event::Cancelled { id },
                Err(end) => end,
            };

            // Une réponse partielle reste dans l'historique ; un tour sans réponse en sort.
            if reply.is_empty() {
                self.history.pop();
            } else {
                self.history.push(Message::text(Role::Assistant, reply));
            }
            if events.send(end).await.is_err() {
                return;
            }
        }
    }

    /// Relaie le flux du provider et renvoie l'événement de fin de tour.
    async fn turn(&self, id: u64, reply: &mut String, events: &mpsc::Sender<Event>) -> Event {
        let start = Event::MessageStart {
            id,
            bot: self.bot.name.clone(),
        };
        let _ = events.send(start).await;
        let mut stream = self.provider.stream(Request {
            model: self.bot.model.clone(),
            system: self.system.clone(),
            messages: self.history.clone(),
            max_tokens: self.bot.max_tokens,
        });
        while let Some(chunk) = stream.next().await {
            match chunk {
                Ok(Chunk::Text(text)) => {
                    reply.push_str(&text);
                    let _ = events.send(Event::Delta { id, text }).await;
                }
                Ok(Chunk::Done { usage, stop_reason }) => {
                    return Event::MessageEnd {
                        id,
                        usage,
                        stop_reason,
                    };
                }
                Err(e) => {
                    return Event::Error {
                        message: e.to_string(),
                    };
                }
            }
        }
        Event::Error {
            message: "flux terminé sans fin de message".into(),
        }
    }
}
