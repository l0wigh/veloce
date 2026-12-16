//! Un bot et son historique : la boucle modèle → outils → modèle.

use std::sync::{Arc, Mutex};

use futures::StreamExt;
use tokio::sync::mpsc;
use veloce_policy::{Access, Decision, Mode, Policy, turn_id};
use veloce_proto::{BotSpec, ContentPart, Event, Message, Role, ToolCall, Usage};
use veloce_providers::{Chunk, Provider, Request};
use veloce_tools::{Call, Context, Tool, truncate};

/// Garde-fou contre un modèle qui appelle des outils sans fin.
const MAX_STEPS: usize = 50;

/// Outil par lequel un bot renonce à parler : le tour s'arrête aussitôt.
pub const PASS: &str = "pass";

pub type Permissions = mpsc::UnboundedReceiver<(String, bool)>;

pub struct Agent {
    pub bot: BotSpec,
    pub(crate) system: String,
    pub(crate) provider: Arc<dyn Provider>,
    pub(crate) tools: Vec<Arc<dyn Tool>>,
    pub(crate) guard: Option<(Policy, Context)>,
    pub(crate) history: Vec<Message>,
    /// Tokens consommés par les bots sollicités pendant le tour.
    pub(crate) delegated: Arc<Mutex<Usage>>,
    state: Turn,
    passed: bool,
}

/// Ce qu'un tour a produit.
pub struct Outcome {
    pub text: String,
    pub passed: bool,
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

/// Certains modèles écrivent « pass » au lieu d'appeler l'outil. Pris pour un
/// message, il relancerait les autres bots sans fin.
fn is_written_pass(text: &str) -> bool {
    let mut passes = false;
    let only = text.split_whitespace().all(|word| {
        let word = word
            .trim_matches(|c: char| !c.is_alphanumeric() && c != '@')
            .to_ascii_lowercase();
        passes |= word == "pass" || (word.starts_with('@') && word.ends_with("pass"));
        word.is_empty() || word == "pass" || word.starts_with('@')
    });
    only && passes
}

pub(crate) fn add_usage(total: &mut Usage, usage: Usage) {
    total.input_tokens += usage.input_tokens;
    total.output_tokens += usage.output_tokens;
    total.cache_read_tokens += usage.cache_read_tokens;
    total.cache_write_tokens += usage.cache_write_tokens;
}

impl Agent {
    pub fn new(bot: BotSpec, persona: &str, provider: Arc<dyn Provider>) -> Self {
        let system = system_prompt(&bot, persona);
        Self {
            bot,
            system,
            provider,
            tools: Vec::new(),
            guard: None,
            history: Vec::new(),
            delegated: Arc::default(),
            state: Turn::default(),
            passed: false,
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

    /// Prend la définition rechargée d'un bot sans perdre son historique.
    pub(crate) fn reload(&mut self, fresh: Agent) {
        let history = std::mem::take(&mut self.history);
        *self = fresh;
        self.history = history;
    }

    pub(crate) fn same_setup(&self, other: &Agent) -> bool {
        self.bot == other.bot && self.system == other.system
    }

    /// Ajoute le message auquel `respond` répondra.
    pub(crate) fn begin(&mut self, input: String) {
        self.history.push(Message::text(Role::User, input));
        self.state = Turn::default();
        self.passed = false;
    }

    /// Range le tour, terminé ou interrompu. Sans réponse, le message reçu est
    /// retiré, sauf si le bot a choisi de passer : il l'a alors bien lu.
    pub(crate) fn finish(&mut self) -> Outcome {
        self.state.close();
        let done = std::mem::take(&mut self.state.done);
        let text = done
            .iter()
            .filter(|m| m.role == Role::Assistant)
            .map(Message::plain_text)
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        if done.is_empty() && !self.passed {
            self.history.pop();
        } else if !self.passed || !text.is_empty() {
            self.history.extend(done);
        }
        Outcome {
            text,
            passed: self.passed,
        }
    }

    /// Boucle agentique : modèle, outils, modèle… jusqu'à une réponse sans appel.
    /// Annulable à tout moment ; `finish` doit suivre dans tous les cas.
    pub(crate) async fn respond(
        &mut self,
        id: u64,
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
            messages.extend_from_slice(&self.state.done);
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
                        self.state.push_text(&text);
                        let _ = events.send(Event::Delta { id, text }).await;
                    }
                    Some(Ok(Chunk::Reasoning(r))) => {
                        self.state.parts.push(ContentPart::Reasoning(r))
                    }
                    Some(Ok(Chunk::ToolCall(call))) => {
                        self.state.parts.push(ContentPart::ToolCall(call.clone()));
                        calls.push(call);
                    }
                    Some(Ok(Chunk::Done { usage, stop_reason })) => {
                        add_usage(&mut total, usage);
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
            self.passed = calls.iter().any(|c| c.name == PASS);
            if calls.is_empty()
                && self.tools.iter().any(|t| t.def().name == PASS)
                && is_written_pass(&self.state.text())
            {
                // Rien n'en reste dans l'historique, pour ne pas l'encourager.
                self.state.parts.clear();
                self.passed = true;
            }
            if calls.is_empty() || self.passed {
                add_usage(
                    &mut total,
                    std::mem::take(&mut *self.delegated.lock().unwrap()),
                );
                if self.passed {
                    // Les autres appels du même message ne sont pas exécutés.
                    return Event::Passed { id };
                }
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
                self.state.results.push(ContentPart::ToolResult {
                    call_id: call.id,
                    content,
                    is_error,
                });
                let _ = events.send(result).await;
            }
            self.state.close();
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
                    Access::Shell(s) | Access::Network(s) | Access::Talk(s) | Access::Manage(s) => {
                        s.clone()
                    }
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
    /// Texte de l'étape en cours.
    fn text(&self) -> String {
        self.parts
            .iter()
            .filter_map(|p| match p {
                ContentPart::Text { text } => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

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
