//! Une conversation avec un bot, pilotée par le protocole.

use std::collections::VecDeque;
use std::sync::Arc;

use tokio::sync::mpsc;
use veloce_policy::Policy;
use veloce_proto::{BotSpec, Command, Event};
use veloce_providers::Provider;
use veloce_tools::{Context, Tool};

use crate::agent::Agent;
use crate::config::ConfigError;
use crate::team::Team;

pub struct Session {
    agent: Agent,
    /// Source de rechargement à chaud.
    team: Option<(Team, String)>,
    next_id: u64,
}

/// Côté interface du transport in-process. Fermer `commands` arrête la session.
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

/// Exécute un tour en écoutant les commandes. `None` si l'interface est partie ;
/// les messages reçus pendant le tour vont dans `queued`.
pub(crate) async fn drive(
    agent: &mut Agent,
    id: u64,
    commands: &mut mpsc::Receiver<Command>,
    events: &mpsc::Sender<Event>,
    queued: &mut VecDeque<Command>,
) -> Option<Event> {
    let (permission_tx, permission_rx) = mpsc::unbounded_channel();
    let turn = agent.respond(id, events, permission_rx);
    tokio::pin!(turn);
    loop {
        tokio::select! {
            end = &mut turn => return Some(end),
            command = commands.recv() => match command? {
                Command::Cancel => return Some(Event::Cancelled { id }),
                Command::Permission { call_id, allow } => {
                    let _ = permission_tx.send((call_id, allow));
                }
                other => queued.push_back(other),
            },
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
            team: None,
            next_id: 1,
        }
    }

    /// Session dont le bot suit les changements de configuration.
    pub fn from_team(team: Team, name: &str) -> Result<Self, ConfigError> {
        let mut session = Self::from_agent(team.agent(name)?);
        session.team = Some((team, name.to_owned()));
        Ok(session)
    }

    fn refresh(&mut self) {
        // Une définition momentanément invalide laisse le bot tel quel.
        if let Some(Ok(fresh)) = self.team.as_ref().map(|(team, name)| team.agent(name)) {
            if self.agent.same_setup(&fresh) {
                self.agent.guard = fresh.guard;
            } else {
                self.agent.reload(fresh);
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

    /// Démarre la session sur le runtime tokio courant.
    pub fn spawn(self) -> Handle {
        let (handle, commands, events) = Handle::pair();
        tokio::spawn(self.run(commands, events));
        handle
    }

    async fn run(mut self, mut commands: mpsc::Receiver<Command>, events: mpsc::Sender<Event>) {
        let mut queued = VecDeque::new();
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
            self.refresh();
            self.agent.begin(text);
            let Some(end) = drive(&mut self.agent, id, &mut commands, &events, &mut queued).await
            else {
                return;
            };
            // Une réponse partielle reste dans l'historique ; un tour sans rien en sort.
            self.agent.finish();
            if events.send(end).await.is_err() {
                return;
            }
        }
    }
}
