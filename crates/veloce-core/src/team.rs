//! Construit les bots à partir de la configuration et leur donne les outils
//! pour se parler et en créer d'autres.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use futures::future::{BoxFuture, FutureExt};
use serde_json::{Value, json};
use veloce_memory::{MemoryStore, Store};
use veloce_policy::{Access, Checkpoints};
use veloce_proto::{BotSpec, Conversation, Profile, ToolDef};
use veloce_providers::Provider;
use veloce_tools::{Call, Context, Tool, builtins};

use crate::agent::{Agent, PASS};
use crate::config::{self, Config, ConfigError};
use crate::docs;
use crate::skills::{self, Skills};

pub(crate) const ASK: &str = "ask";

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
    /// Canonique ; `None` : aucun accès aux fichiers ni au shell.
    pub folder: Option<PathBuf>,
    /// Remplace le profil des bots.
    pub profile: Option<Profile>,
    pub providers: ProviderFactory,
    /// Mémoire et conversations ; absente, rien n'est conservé.
    pub store: Option<Arc<Store>>,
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
    pub fn new(global: PathBuf, project: Option<PathBuf>, folder: Option<PathBuf>) -> Self {
        Self {
            global,
            project,
            folder,
            profile: None,
            providers: Arc::new(|config: &Config, name: &str| config.provider(name)),
            store: None,
        }
    }

    pub fn open_store(&mut self) -> Result<Arc<Store>, ConfigError> {
        let path = self.global.join("veloce.db");
        let store = Arc::new(Store::open(&path).map_err(ConfigError::Memory)?);
        self.store = Some(store.clone());
        Ok(store)
    }

    /// Dossier des conversations, tel qu'il est enregistré.
    pub fn folder_name(&self) -> Option<String> {
        self.folder.as_ref().map(|f| f.display().to_string())
    }

    /// Dernière conversation de ce bot dans ce dossier, ou une neuve.
    pub fn conversation(&self, bot: &str, new: bool) -> Result<Conversation, ConfigError> {
        let store = self.store()?;
        let folder = self.folder_name();
        let latest = if new {
            None
        } else {
            store
                .latest(bot, folder.as_deref())
                .map_err(ConfigError::Memory)?
        };
        match latest {
            Some(conversation) => Ok(conversation),
            None => store
                .create_conversation(bot, folder.as_deref())
                .map_err(ConfigError::Memory),
        }
    }

    /// La même équipe dans un autre dossier, avec la config de projet qui s'y
    /// trouve ; `None` pour le dossier par défaut.
    pub fn in_folder(&self, folder: Option<&str>) -> Result<Team, ConfigError> {
        let mut team = self.clone();
        (team.folder, team.project) = (None, None);
        if let Some(folder) = folder {
            let path = std::fs::canonicalize(folder)
                .ok()
                .filter(|p| p.is_dir())
                .ok_or_else(|| ConfigError::Memory(format!("dossier {folder} introuvable")))?;
            team.project = config::project_dir(&path, &team.global);
            team.folder = Some(path);
        }
        Ok(team)
    }

    pub(crate) fn store(&self) -> Result<&Arc<Store>, ConfigError> {
        self.store
            .as_ref()
            .ok_or_else(|| ConfigError::Memory("aucune base ouverte".into()))
    }

    /// Skills globaux et, dans un dossier, ceux de son projet.
    pub fn skills(&self) -> Skills {
        let project = self
            .project
            .clone()
            .or_else(|| self.folder.as_ref().map(|f| f.join(".veloce")))
            .filter(|p| *p != self.global);
        Skills {
            global: self.global.clone(),
            project,
        }
    }

    /// Portées visibles par un bot.
    pub fn scopes(&self, bot: &str) -> Vec<String> {
        let project = self.folder_name().map(|f| format!("project:{f}"));
        std::iter::once(format!("bot:{bot}"))
            .chain(project)
            .chain(["global".into()])
            .collect()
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
        // Le dossier par défaut n'est créé que pour un bot qui s'en servira.
        let workspace = match &self.folder {
            Some(folder) => folder.clone(),
            None if names.iter().any(|n| uses_files(n)) => config.default_folder()?,
            None => PathBuf::new(),
        };
        let policy = config.policy(bot.policy, workspace.clone())?;
        let context = Context {
            checkpoints: Checkpoints::new(&self.global, &workspace),
            private: self.global.clone(),
            workspace,
        };
        let (social, plain): (Vec<String>, Vec<String>) = names
            .iter()
            .cloned()
            .partition(|n| matches!(n.as_str(), "ask" | "memory" | "skills"));
        let mut tools = builtins(&plain).map_err(ConfigError::Tool)?;
        let mut agent = Agent::new(bot.clone(), &persona, provider);
        let memory = self
            .store
            .as_ref()
            .filter(|_| social.iter().any(|n| n == "memory"));
        if let Some(store) = memory {
            let scopes = self.scopes(&bot.name);
            agent.system.push_str(&pinned(store, &scopes)?);
            for kind in [
                Recollection::Save,
                Recollection::Search,
                Recollection::Forget,
            ] {
                tools.push(Arc::new(MemoryTool {
                    store: store.clone(),
                    scopes: scopes.clone(),
                    kind,
                }));
            }
        }

        let peers = peers(&config, &bot.name);
        // Tout bot lit les skills intégrés ; les autres demandent l'outil `skills`.
        let library = self
            .store
            .as_ref()
            .filter(|_| social.iter().any(|n| n == "skills"))
            .map(|store| (self.skills(), store.clone()));
        let index = match &library {
            Some((skills, _)) => skills.index(),
            None => skills::core_index(),
        };
        agent
            .system
            .push_str(&format!("\nSkills (read one with skill_load):{index}"));
        // Sans les documents, le bot reste utilisable.
        let _ = docs::sync(&self.global);
        tools.push(Arc::new(DocTool {
            global: self.global.clone(),
        }));
        tools.push(Arc::new(SkillTool {
            library: library.clone(),
            author: bot.name.clone(),
            write: false,
        }));
        if library.is_some() {
            tools.push(Arc::new(SkillTool {
                library,
                author: bot.name.clone(),
                write: true,
            }));
        }
        if social.iter().any(|n| n == "ask") && depth < MAX_DEPTH && !peers.is_empty() {
            tools.push(Arc::new(Ask { peers }));
            agent.delegate = Some(Delegate {
                team: self.clone(),
                from: bot.name.clone(),
                ceiling: Ceiling {
                    tools: names.clone(),
                    profile: bot.policy,
                },
                depth,
            });
        }
        if bot.can_create_bots {
            for kind in [
                Manage::Create,
                Manage::Configure,
                Manage::List,
                Manage::Retire,
            ] {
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

fn uses_files(tool: &str) -> bool {
    !matches!(tool, "http_fetch" | "ask" | "memory" | "skills")
}

struct DocTool {
    global: PathBuf,
}

impl Tool for DocTool {
    fn def(&self) -> ToolDef {
        let number = json!({"type": "integer"});
        def(
            "doc_read",
            "Read a shared document; without `name`, list them.",
            json!({"name": {"type": "string"}, "offset": number, "limit": number}),
            &[],
        )
    }

    fn access(&self, args: &Value, _: &Context) -> Result<Access, String> {
        Ok(Access::Talk(
            args["name"].as_str().unwrap_or_default().into(),
        ))
    }

    fn run(&self, call: Call, _: Context) -> BoxFuture<'static, Result<String, String>> {
        let global = self.global.clone();
        async move {
            let number = |key: &str| call.args[key].as_u64().map(|n| n as usize);
            docs::read(
                &global,
                call.args["name"].as_str().filter(|n| !n.is_empty()),
                number("offset").unwrap_or(1),
                number("limit").unwrap_or(usize::MAX),
            )
        }
        .boxed()
    }
}

/// Taille maximale des souvenirs épinglés injectés (environ 150 tokens).
const MAX_PINNED: usize = 600;

fn pinned(store: &Store, scopes: &[String]) -> Result<String, ConfigError> {
    let mut notes = String::new();
    for memory in store.list(scopes).map_err(ConfigError::Memory)? {
        if memory.pinned && notes.len() + memory.text.len() <= MAX_PINNED {
            notes.push_str(&format!("\n- {}", memory.text));
        }
    }
    if !notes.is_empty() {
        notes.insert_str(0, "\nRemembered:");
    }
    Ok(notes)
}

#[derive(Clone, Copy)]
enum Recollection {
    Save,
    Search,
    Forget,
}

struct MemoryTool {
    store: Arc<Store>,
    /// `me`, `project`, `global`, dans cet ordre.
    scopes: Vec<String>,
    kind: Recollection,
}

fn scope(args: &Value, scopes: &[String]) -> Result<String, String> {
    let find = |prefix: &str| scopes.iter().find(|s| s.starts_with(prefix)).cloned();
    match args["scope"].as_str() {
        // Sans dossier, le souvenir par défaut reste propre au bot.
        None => find("project:").or_else(|| find("bot:")),
        Some("me") => find("bot:"),
        Some("project") => find("project:"),
        Some("global") => find("global"),
        Some(_) => None,
    }
    .ok_or_else(|| "scope unavailable here: me, project (needs a folder) or global".into())
}

/// La policy ne distingue que la portée globale des autres.
fn remember(scope: &str) -> Access {
    Access::Remember(if scope == "global" { "global" } else { "local" }.into())
}

impl Tool for MemoryTool {
    fn def(&self) -> ToolDef {
        let string = json!({"type": "string"});
        match self.kind {
            Recollection::Save => def(
                "memory_save",
                "Remember a durable fact across conversations.",
                json!({"text": string,
                       "scope": {"type": "string", "enum": ["me", "project", "global"]},
                       "pinned": {"type": "boolean", "description": "always in your prompt"}}),
                &["text"],
            ),
            Recollection::Search => def(
                "memory_search",
                "Search what was remembered.",
                json!({"query": string}),
                &["query"],
            ),
            Recollection::Forget => def(
                "memory_forget",
                "Delete a memory.",
                json!({"id": {"type": "integer"}}),
                &["id"],
            ),
        }
    }

    fn access(&self, args: &Value, _: &Context) -> Result<Access, String> {
        Ok(match self.kind {
            Recollection::Search => Access::Talk(String::new()),
            Recollection::Save => {
                arg(args, "text")?;
                remember(&scope(args, &self.scopes)?)
            }
            Recollection::Forget => {
                let id = args["id"].as_i64().ok_or("argument `id` required")?;
                remember(&self.store.get(id)?.ok_or("no such memory")?.scope)
            }
        })
    }

    fn run(&self, call: Call, _: Context) -> BoxFuture<'static, Result<String, String>> {
        let (store, scopes, kind) = (self.store.clone(), self.scopes.clone(), self.kind);
        async move {
            match kind {
                Recollection::Save => {
                    let id = store.put(
                        &scope(&call.args, &scopes)?,
                        &arg(&call.args, "text")?,
                        call.args["pinned"].as_bool().unwrap_or(false),
                    )?;
                    Ok(format!("saved as {id}"))
                }
                Recollection::Search => {
                    let found = store.search(&arg(&call.args, "query")?, &scopes, 5)?;
                    Ok(if found.is_empty() {
                        "no match".into()
                    } else {
                        found
                            .iter()
                            .map(|m| format!("{}: {}", m.id, m.text))
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                }
                Recollection::Forget => {
                    let id = call.args["id"].as_i64().ok_or("argument `id` required")?;
                    if store.forget(id, &scopes)? {
                        Ok("forgotten".into())
                    } else {
                        Err("no such memory".into())
                    }
                }
            }
        }
        .boxed()
    }
}

struct SkillTool {
    /// Absent sans l'outil `skills` : seuls les intégrés se lisent.
    library: Option<(Skills, Arc<Store>)>,
    author: String,
    write: bool,
}

impl Tool for SkillTool {
    fn def(&self) -> ToolDef {
        let string = json!({"type": "string"});
        if self.write {
            def(
                "skill_write",
                "Create or rewrite a skill: a reusable procedure for later tasks.",
                json!({"name": string, "description": string,
                       "content": {"type": "string", "description": "markdown steps"},
                       "scope": {"type": "string", "enum": ["project", "global"]}}),
                &["name", "description", "content"],
            )
        } else {
            def(
                "skill_load",
                "Read a skill.",
                json!({"name": string}),
                &["name"],
            )
        }
    }

    fn access(&self, args: &Value, _: &Context) -> Result<Access, String> {
        let name = arg(args, "name")?;
        Ok(if self.write {
            let scope = if self.is_global(args) {
                "global"
            } else {
                "project"
            };
            Access::Learn(format!("{scope}/{name}"))
        } else {
            Access::Talk(name)
        })
    }

    fn run(&self, call: Call, _: Context) -> BoxFuture<'static, Result<String, String>> {
        let library = self.library.clone();
        let (author, write, global) = (self.author.clone(), self.write, self.is_global(&call.args));
        async move {
            let name = arg(&call.args, "name")?;
            let Some((skills, store)) = library else {
                return skills::load_core(&name);
            };
            if !write {
                return skills.load(&name);
            }
            let version = skills.write(
                &store,
                &author,
                &name,
                &arg(&call.args, "description")?,
                &arg(&call.args, "content")?,
                global,
            )?;
            Ok(format!("version {version}"))
        }
        .boxed()
    }
}

impl SkillTool {
    /// Sans projet, un skill ne peut être que global.
    fn is_global(&self, args: &Value) -> bool {
        let project = self.library.as_ref().and_then(|l| l.0.project.as_ref());
        args["scope"] == "global" || project.is_none()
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

/// De quoi solliciter d'autres bots sans leur donner plus de droits que soi.
#[derive(Clone)]
pub(crate) struct Delegate {
    pub team: Team,
    from: String,
    ceiling: Ceiling,
    depth: u8,
}

impl Delegate {
    /// `(bot, question)` demandés.
    pub fn parse(&self, args: &Value) -> Result<(String, String), String> {
        let name = arg(args, "bot")?;
        if name == self.from {
            return Err("you cannot ask yourself".into());
        }
        Ok((name, arg(args, "question")?))
    }

    pub fn agent(&self, name: &str) -> Result<Agent, String> {
        self.team
            .build(name, &Link::default(), Some(&self.ceiling), self.depth + 1)
            .map_err(|e| e.to_string())
    }
}

/// Déclaration de `ask` ; l'agent l'exécute lui-même, il a l'interface sous la main.
struct Ask {
    /// Bots disponibles, une ligne chacun.
    peers: String,
}

impl Tool for Ask {
    fn def(&self) -> ToolDef {
        def(
            ASK,
            &format!(
                "Ask another bot to do or answer something and wait. It works in the same \
                 folder and remembers your earlier requests, not your conversation. Bots:\n{}",
                self.peers
            ),
            json!({"bot": {"type": "string"}, "question": {"type": "string"}}),
            &["bot", "question"],
        )
    }

    fn access(&self, args: &Value, _: &Context) -> Result<Access, String> {
        Ok(Access::Talk(arg(args, "bot")?))
    }

    fn run(&self, _: Call, _: Context) -> BoxFuture<'static, Result<String, String>> {
        async { Err("ask is run by the agent".into()) }.boxed()
    }
}

#[derive(Clone, Copy)]
enum Manage {
    Create,
    Configure,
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
            Manage::Configure => def(
                "bot_configure",
                "Change a bot you created.",
                json!({"name": name, "persona": {"type": "string"},
                       "tools": {"type": "array", "items": {"type": "string"}},
                       "model": {"type": "string"}}),
                &["name"],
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
                Manage::Configure => configure(&config, &parent, &call.args),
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

/// Outils demandés, tous possédés par le parent.
fn granted(parent: &BotSpec, args: &Value) -> Result<Option<Vec<String>>, String> {
    let Some(list) = args["tools"].as_array() else {
        return Ok(None);
    };
    let tools: Vec<String> = list
        .iter()
        .map(|t| t.as_str().map(str::to_owned).ok_or("tools: list of names"))
        .collect::<Result<_, _>>()?;
    match tools.iter().find(|t| !parent.tools.contains(t)) {
        Some(extra) => Err(format!("you do not have the tool {extra}")),
        None => Ok(Some(tools)),
    }
}

fn configure(config: &Config, parent: &BotSpec, args: &Value) -> Result<String, String> {
    let name = arg(args, "name")?;
    let mut bot = config.bot(&name).map_err(|e| e.to_string())?.clone();
    if bot.parent.as_ref() != Some(&parent.name) {
        return Err(format!("{name} was not created by you"));
    }
    if let Some(tools) = granted(parent, args)? {
        bot.tools = tools;
    }
    if let Some(model) = args["model"].as_str() {
        bot.model = model.to_owned();
    }
    bot.policy = bot.policy.min(parent.policy);
    config
        .update_bot(&bot, args["persona"].as_str())
        .map_err(|e| e.to_string())?;
    Ok(format!("{name} updated"))
}

/// L'enfant reçoit un sous-ensemble des droits du parent.
fn create(team: &Team, config: &Config, parent: &BotSpec, args: &Value) -> Result<String, String> {
    let name = arg(args, "name")?;
    let tools = granted(parent, args)?.unwrap_or_default();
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
        context_window: parent.context_window,
        light_model: parent.light_model.clone(),
        reflect_every: parent.reflect_every,
        judge_model: parent.judge_model.clone(),
    };
    let root = team.project.as_ref().unwrap_or(&team.global);
    config
        .create_bot(root, &bot, &arg(args, "persona")?)
        .map_err(|e| e.to_string())?;
    Ok(format!("{name} created"))
}
