//! Une conversation avec un bot, pilotée par le protocole.

use std::sync::Arc;

use futures::StreamExt;
use tokio::sync::mpsc;
use veloce_policy::{Access, Decision, Mode, Policy, turn_id};
use veloce_proto::{BotSpec, Command, ContentPart, Event, Message, Role, ToolCall, Usage};
use veloce_providers::{Chunk, Provider, Request};
use veloce_tools::{Call, Context, Tool, truncate};

/// Garde-fou contre un modèle qui appelle des outils sans fin.
const MAX_STEPS: usize = 50;

type Permissions = mpsc::UnboundedReceiver<(String, bool)>;

pub struct Session {
    bot: BotSpec,
    system: String,
    provider: Arc<dyn Provider>,
    tools: Vec<Arc<dyn Tool>>,
    guard: Option<(Policy, Context)>,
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
    // Sans cette précision, un modèle peut se prendre pour un autre.
    let mut system = format!(
        "You are {}, a bot running on model {}.",
        bot.name, bot.model
    );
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
            tools: Vec::new(),
            guard: None,
            history: Vec::new(),
            next_id: 1,
        }
    }

    /// Donne des outils au bot, sous le contrôle de `policy`.
    pub fn with_tools(
        mut self,
        tools: Vec<Arc<dyn Tool>>,
        policy: Policy,
        context: Context,
    ) -> Self {
        if !tools.is_empty() {
            self.system.push_str(&format!(
                "\nProject folder: {}",
                context.workspace.display()
            ));
        }
        self.tools = tools;
        self.guard = Some((policy, context));
        self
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
            // `Cancel` et `Permission` hors d'un tour sont sans objet.
            let Command::SendMessage { text } = command else {
                continue;
            };

            let id = self.next_id;
            self.next_id += 1;
            self.history.push(Message::text(Role::User, text));
            let mut state = Turn::default();
            let (permission_tx, permission_rx) = mpsc::unbounded_channel();

            let cancelled = {
                let turn = self.turn(id, &mut state, &events, permission_rx);
                tokio::pin!(turn);
                loop {
                    tokio::select! {
                        end = &mut turn => break Err(end),
                        command = commands.recv() => match command {
                            Some(Command::Cancel) => break Ok(()),
                            Some(Command::Permission { call_id, allow }) => {
                                let _ = permission_tx.send((call_id, allow));
                            }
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

            // Une réponse partielle reste dans l'historique ; un tour sans rien en sort.
            state.close();
            if state.done.is_empty() {
                self.history.pop();
            } else {
                self.history.append(&mut state.done);
            }
            if events.send(end).await.is_err() {
                return;
            }
        }
    }

    /// Boucle agentique : modèle, outils, modèle… jusqu'à une réponse sans appel.
    async fn turn(
        &self,
        id: u64,
        state: &mut Turn,
        events: &mpsc::Sender<Event>,
        mut permissions: Permissions,
    ) -> Event {
        let start = Event::MessageStart {
            id,
            bot: self.bot.name.clone(),
        };
        let _ = events.send(start).await;
        let checkpoint = turn_id();
        let mut total = Usage::default();

        for _ in 0..MAX_STEPS {
            let mut messages = self.history.clone();
            messages.extend_from_slice(&state.done);
            let mut stream = self.provider.stream(Request {
                model: self.bot.model.clone(),
                system: self.system.clone(),
                messages,
                max_tokens: self.bot.max_tokens,
                tools: self.tools.iter().map(|t| t.def()).collect(),
            });
            let mut calls = Vec::new();
            let stop_reason = loop {
                match stream.next().await {
                    Some(Ok(Chunk::Text(text))) => {
                        state.push_text(&text);
                        let _ = events.send(Event::Delta { id, text }).await;
                    }
                    Some(Ok(Chunk::Reasoning(r))) => state.parts.push(ContentPart::Reasoning(r)),
                    Some(Ok(Chunk::ToolCall(call))) => {
                        state.parts.push(ContentPart::ToolCall(call.clone()));
                        calls.push(call);
                    }
                    Some(Ok(Chunk::Done { usage, stop_reason })) => {
                        total.input_tokens += usage.input_tokens;
                        total.output_tokens += usage.output_tokens;
                        total.cache_read_tokens += usage.cache_read_tokens;
                        total.cache_write_tokens += usage.cache_write_tokens;
                        break stop_reason;
                    }
                    Some(Err(e)) => {
                        return Event::Error {
                            message: e.to_string(),
                        };
                    }
                    None => {
                        return Event::Error {
                            message: "flux terminé sans fin de message".into(),
                        };
                    }
                }
            };
            if calls.is_empty() {
                return Event::MessageEnd {
                    id,
                    usage: total,
                    stop_reason,
                };
            }
            for call in calls {
                let requested = Event::ToolCallRequested {
                    id,
                    call: call.clone(),
                };
                let _ = events.send(requested).await;
                let outcome = self
                    .call(id, &call, &checkpoint, events, &mut permissions)
                    .await;
                let is_error = outcome.is_err();
                let content = truncate(outcome.unwrap_or_else(|e| e));
                let result = Event::ToolResult {
                    id,
                    call_id: call.id.clone(),
                    content: content.clone(),
                    is_error,
                };
                state.results.push(ContentPart::ToolResult {
                    call_id: call.id,
                    content,
                    is_error,
                });
                let _ = events.send(result).await;
            }
            state.close();
        }
        Event::Error {
            message: format!("arrêt après {MAX_STEPS} étapes d'outils"),
        }
    }

    /// Un appel d'outil, soumis à la policy.
    async fn call(
        &self,
        id: u64,
        call: &ToolCall,
        checkpoint: &str,
        events: &mpsc::Sender<Event>,
        permissions: &mut Permissions,
    ) -> Result<String, String> {
        let unknown = || format!("unknown tool: {}", call.name);
        let (policy, context) = self.guard.as_ref().ok_or_else(unknown)?;
        let tool = self
            .tools
            .iter()
            .find(|t| t.def().name == call.name)
            .ok_or_else(unknown)?;
        let access = tool.access(&call.arguments, context)?;
        let mode = match policy.evaluate(&call.name, &access) {
            Decision::Allow(mode) => mode,
            Decision::Deny(reason) => return Err(format!("refused by policy: {reason}")),
            Decision::Ask(reason) => {
                let summary = match &access {
                    Access::Read(p) | Access::Write(p) => p.display().to_string(),
                    Access::Shell(s) | Access::Network(s) => s.clone(),
                };
                let asked = Event::PermissionAsked {
                    id,
                    call_id: call.id.clone(),
                    summary: format!("{} {summary}", call.name),
                    reason,
                };
                let _ = events.send(asked).await;
                loop {
                    match permissions.recv().await {
                        Some((answered, allow)) if answered == call.id => {
                            if allow {
                                break Mode::Full;
                            }
                            return Err("refused by the user".into());
                        }
                        Some(_) => {}
                        None => return Err("no answer to the permission request".into()),
                    }
                }
            }
        };
        let call = Call {
            args: call.arguments.clone(),
            mode,
            turn: checkpoint.to_owned(),
        };
        tool.run(call, context.clone()).await
    }
}

/// Ce qu'un tour a produit, conservé même s'il est interrompu.
#[derive(Default)]
struct Turn {
    done: Vec<Message>,
    parts: Vec<ContentPart>,
    results: Vec<ContentPart>,
}

impl Turn {
    fn push_text(&mut self, text: &str) {
        match self.parts.last_mut() {
            Some(ContentPart::Text { text: last }) => last.push_str(text),
            _ => self.parts.push(ContentPart::Text { text: text.into() }),
        }
    }

    /// Range l'étape en cours. Chaque appel reçoit un résultat : les API
    /// refusent un historique où il en manque un.
    fn close(&mut self) {
        let mut parts = std::mem::take(&mut self.parts);
        let mut results = std::mem::take(&mut self.results);
        if parts.iter().all(|p| matches!(p, ContentPart::Reasoning(_))) {
            parts.clear();
        }
        let missing: Vec<ContentPart> = parts
            .iter()
            .filter_map(|p| match p {
                ContentPart::ToolCall(c) => Some(&c.id),
                _ => None,
            })
            .skip(results.len())
            .map(|id| ContentPart::ToolResult {
                call_id: id.clone(),
                content: "interrupted".into(),
                is_error: true,
            })
            .collect();
        results.extend(missing);
        if !parts.is_empty() {
            self.done.push(Message {
                role: Role::Assistant,
                content: parts,
            });
        }
        if !results.is_empty() {
            self.done.push(Message {
                role: Role::Tool,
                content: results,
            });
        }
    }
}
