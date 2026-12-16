//! Construit les bots à partir de la configuration et leur donne les outils
//! pour se parler et en créer d'autres.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use futures::future::{BoxFuture, FutureExt};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use veloce_policy::{Access, Checkpoints};
use veloce_proto::{BotSpec, Event, Profile, ToolDef, Usage};
use veloce_providers::Provider;
use veloce_tools::{Call, Context, Tool, builtins};

use crate::agent::{Agent, PASS, add_usage};
use crate::config::{Config, ConfigError};

/// Profondeur maximale de `ask` imbriqués.
const MAX_DEPTH: u8 = 3;

pub type ProviderFactory =
    Arc<dyn Fn(&Config, &str) -> Result<Arc<dyn Provider>, ConfigError> + Send + Sync>;

/// Note privée déposée par `send`.
#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    pub from: String,
    pub to: String,
    pub text: String,
}

#[derive(Clone)]
pub struct Team {
    pub global: PathBuf,
    pub project: Option<PathBuf>,
    /// Canonique.
    pub workspace: PathBuf,
    /// Remplace le profil des bots.
    pub profile: Option<Profile>,
    pub providers: ProviderFactory,
}

/// Droits qu'un bot sollicité ne peut pas dépasser.
#[derive(Clone)]
pub(crate) struct Ceiling {
    tools: Vec<String>,
    profile: Profile,
}

/// Ce qui relie un bot à un salon.
#[derive(Clone, Default)]
pub(crate) struct Link {
    /// Membres du salon ; vide hors salon, où `send` et `pass` n'existent pas.
    pub members: Vec<String>,
    pub notes: Arc<Mutex<Vec<Note>>>,
}

impl Team {
    pub fn new(global: PathBuf, project: Option<PathBuf>, workspace: PathBuf) -> Self {
        Self {
            global,
            project,
            workspace,
            profile: None,
            providers: Arc::new(|config: &Config, name: &str| config.provider(name)),
        }
    }

    /// Relit la configuration : les changements prennent effet au tour suivant.
    pub fn config(&self) -> Result<Config, ConfigError> {
        Config::load(&self.global, self.project.as_deref())
    }

    /// Bot prêt à converser, hors salon.
    pub fn agent(&self, name: &str) -> Result<Agent, ConfigError> {
        self.build(name, &Link::default(), None, 0)
    }

    pub(crate) fn build(
        &self,
        name: &str,
        link: &Link,
        ceiling: Option<&Ceiling>,
        depth: u8,
    ) -> Result<Agent, ConfigError> {
        let config = self.config()?;
        let mut bot = config.bot(name)?.clone();
        bot.policy = self.profile.unwrap_or(bot.policy);
        let mut names = bot.tools.clone();
        if let Some(ceiling) = ceiling {
            bot.policy = bot.policy.min(ceiling.profile);
            names.retain(|n| ceiling.tools.contains(n));
            bot.can_create_bots = false;
        }
        let persona = config.persona(&bot)?;
        let provider = (self.providers)(&config, &bot.provider)?;
        let policy = config.policy(bot.policy, self.workspace.clone())?;
        let context = Context {
            workspace: self.workspace.clone(),
            private: self.global.clone(),
            checkpoints: Checkpoints::new(&self.global, &self.workspace),
        };

        let (social, plain): (Vec<String>, Vec<String>) =
            names.iter().cloned().partition(|n| n == "ask");
        let mut tools = builtins(&plain).map_err(ConfigError::Tool)?;
        let mut agent = Agent::new(bot.clone(), &persona, provider);

        let peers = peers(&config, &bot.name);
        if !social.is_empty() && depth < MAX_DEPTH && !peers.is_empty() {
            tools.push(Arc::new(Ask {
                peers,
                team: self.clone(),
                from: bot.name.clone(),
                ceiling: Ceiling {
                    tools: names.clone(),
                    profile: bot.policy,
                },
                depth,
                usage: agent.delegated.clone(),
            }));
        }
        if bot.can_create_bots {
            for kind in [Manage::Create, Manage::List, Manage::Retire] {
                tools.push(Arc::new(BotTool {
                    team: self.clone(),
                    parent: bot.clone(),
                    kind,
                }));
            }
        }
        if !link.members.is_empty() {
            tools.push(Arc::new(Pass));
            tools.push(Arc::new(SendNote {
                from: bot.name.clone(),
                link: link.clone(),
            }));
        }
        agent = agent.with_tools(tools, policy, context);
        Ok(agent)
    }
}

/// Les autres bots, décrits par la première ligne de leur persona.
fn peers(config: &Config, me: &str) -> String {
    config
        .bots
        .values()
        .filter(|b| b.name != me)
        .map(|b| {
            let persona = config.persona(b).unwrap_or_default();
            let about: String = persona
                .lines()
                .next()
                .unwrap_or_default()
                .chars()
                .take(80)
                .collect();
            format!("- {} : {about}", b.name)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn def(name: &str, description: &str, properties: Value, required: &[&str]) -> ToolDef {
    ToolDef {
        name: name.into(),
        description: description.into(),
        schema: json!({"type": "object", "properties": properties, "required": required}),
    }
}

fn arg(args: &Value, name: &str) -> Result<String, String> {
    args[name]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| format!("argument `{name}` (text) required"))
}

struct Pass;

impl Tool for Pass {
    fn def(&self) -> ToolDef {
        def(PASS, "Say nothing this turn.", json!({}), &[])
    }

    fn access(&self, _: &Value, _: &Context) -> Result<Access, String> {
        Ok(Access::Talk(String::new()))
    }

    fn run(&self, _: Call, _: Context) -> BoxFuture<'static, Result<String, String>> {
        async { Ok(String::new()) }.boxed()
    }
}

struct SendNote {
    from: String,
    link: Link,
}

impl Tool for SendNote {
    fn def(&self) -> ToolDef {
        def(
            "send",
            "Send a private note to a bot of this room; it gets the next turn.",
            json!({"to": {"type": "string"}, "message": {"type": "string"}}),
            &["to", "message"],
        )
    }

    fn access(&self, args: &Value, _: &Context) -> Result<Access, String> {
        Ok(Access::Talk(arg(args, "to")?))
    }

    fn run(&self, call: Call, _: Context) -> BoxFuture<'static, Result<String, String>> {
        let (from, link) = (self.from.clone(), self.link.clone());
        async move {
            let to = arg(&call.args, "to")?;
            if to == from || !link.members.contains(&to) {
                return Err(format!("no other bot named {to} in this room"));
            }
            link.notes.lock().unwrap().push(Note {
                from,
                to,
                text: arg(&call.args, "message")?,
            });
            Ok("sent".into())
        }
        .boxed()
    }
}

/// Question à un autre bot, dans une conversation neuve : pas d'interblocage.
struct Ask {
    /// Bots disponibles, une ligne chacun.
    peers: String,
    team: Team,
    from: String,
    ceiling: Ceiling,
    depth: u8,
    usage: Arc<Mutex<Usage>>,
}

impl Tool for Ask {
    fn def(&self) -> ToolDef {
        def(
            "ask",
            &format!(
                "Ask another bot and wait for its answer. It only sees your question. Bots:\n{}",
                self.peers
            ),
            json!({"bot": {"type": "string"}, "question": {"type": "string"}}),
            &["bot", "question"],
        )
    }

    fn access(&self, args: &Value, _: &Context) -> Result<Access, String> {
        Ok(Access::Talk(arg(args, "bot")?))
    }

    fn run(&self, call: Call, _: Context) -> BoxFuture<'static, Result<String, String>> {
        let (team, from) = (self.team.clone(), self.from.clone());
        let (ceiling, depth, usage) = (self.ceiling.clone(), self.depth, self.usage.clone());
        async move {
            let name = arg(&call.args, "bot")?;
            if name == from {
                return Err("you cannot ask yourself".into());
            }
            let question = arg(&call.args, "question")?;
            let mut agent = team
                .build(&name, &Link::default(), Some(&ceiling), depth + 1)
                .map_err(|e| e.to_string())?;
            agent.begin(format!("{from}: {question}"));
            // Personne n'écoute les demandes de permission : elles sont refusées.
            let (events, mut drain) = mpsc::channel::<Event>(64);
            let (_, permissions) = mpsc::unbounded_channel();
            let end = {
                let turn = agent.respond(0, &events, permissions);
                tokio::pin!(turn);
                loop {
                    tokio::select! {
                        end = &mut turn => break end,
                        _ = drain.recv() => {}
                    }
                }
            };
            match end {
                Event::MessageEnd { usage: spent, .. } => {
                    add_usage(&mut usage.lock().unwrap(), spent);
                    Ok(agent.finish().text)
                }
                Event::Error { message } => Err(message),
                _ => Err("no answer".into()),
            }
        }
        .boxed()
    }
}

#[derive(Clone, Copy)]
enum Manage {
    Create,
    List,
    Retire,
}

struct BotTool {
    team: Team,
    parent: BotSpec,
    kind: Manage,
}

impl Tool for BotTool {
    fn def(&self) -> ToolDef {
        let name = json!({"type": "string"});
        match self.kind {
            Manage::Create => def(
                "bot_create",
                "Create a bot. It cannot have more tools or rights than you.",
                json!({"name": name, "persona": {"type": "string"},
                       "tools": {"type": "array", "items": {"type": "string"}},
                       "model": {"type": "string"}}),
                &["name", "persona"],
            ),
            Manage::List => def("bot_list", "List the bots.", json!({}), &[]),
            Manage::Retire => def(
                "bot_retire",
                "Delete a bot you created.",
                json!({"name": name}),
                &["name"],
            ),
        }
    }

    fn access(&self, args: &Value, _: &Context) -> Result<Access, String> {
        Ok(match self.kind {
            Manage::List => Access::Talk(String::new()),
            _ => Access::Manage(arg(args, "name")?),
        })
    }

    fn run(&self, call: Call, _: Context) -> BoxFuture<'static, Result<String, String>> {
        let (team, parent, kind) = (self.team.clone(), self.parent.clone(), self.kind);
        async move {
            let config = team.config().map_err(|e| e.to_string())?;
            match kind {
                Manage::List => Ok(config
                    .bots
                    .values()
                    .map(|b| format!("{}\t{}", b.name, b.model))
                    .collect::<Vec<_>>()
                    .join("\n")),
                Manage::Create => create(&team, &config, &parent, &call.args),
                Manage::Retire => {
                    let name = arg(&call.args, "name")?;
                    let bot = config.bot(&name).map_err(|e| e.to_string())?;
                    if bot.parent.as_ref() != Some(&parent.name) {
                        return Err(format!("{name} was not created by you"));
                    }
                    config.remove_bot(&name).map_err(|e| e.to_string())?;
                    Ok(format!("{name} retired"))
                }
            }
        }
        .boxed()
    }
}

/// L'enfant reçoit un sous-ensemble des droits du parent.
fn create(team: &Team, config: &Config, parent: &BotSpec, args: &Value) -> Result<String, String> {
    let name = arg(args, "name")?;
    let tools: Vec<String> = match args["tools"].as_array() {
        None => Vec::new(),
        Some(list) => list
            .iter()
            .map(|t| t.as_str().map(str::to_owned).ok_or("tools: list of names"))
            .collect::<Result<_, _>>()?,
    };
    if let Some(extra) = tools.iter().find(|t| !parent.tools.contains(t)) {
        return Err(format!("you do not have the tool {extra}"));
    }
    let bot = BotSpec {
        name: name.clone(),
        provider: parent.provider.clone(),
        model: args["model"].as_str().unwrap_or(&parent.model).to_owned(),
        persona: Some(name.clone()),
        max_tokens: parent.max_tokens,
        tools,
        policy: parent.policy,
        can_create_bots: false,
        parent: Some(parent.name.clone()),
    };
    let root = team.project.as_ref().unwrap_or(&team.global);
    config
        .create_bot(root, &bot, &arg(args, "persona")?)
        .map_err(|e| e.to_string())?;
    Ok(format!("{name} created"))
}
