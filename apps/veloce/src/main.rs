mod apply;
mod chat;
mod doctor;
mod envfile;
mod init;
mod install;
mod login;
mod mcp_bridge;
mod out;
mod providers;
mod quotas;
mod serve;
mod service;
mod setup;
mod uninstall;
mod update;
mod usage;
mod voice;
mod web;

use std::time::Duration;

use anyhow::{Context as _, Result};
use clap::{CommandFactory as _, FromArgMatches as _, Parser, Subcommand};
use veloce_core::data::{self, Export, Import, Level};
use veloce_core::hub::Hub;
use veloce_core::{Config, MemoryStore, Room, RoomMode, RoomSpec, Session, Team, config};
use veloce_i18n::t;
use veloce_policy::Checkpoints;
use veloce_proto::Profile;

#[derive(Parser)]
#[command(name = "veloce", version, about = "Multi-bot AI harness")]
struct Cli {
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Creates the global configuration and example bots.
    Init {
        /// Provider of the default bot: anthropic, openai, openrouter,
        /// opencode, opencode-go, ollama or claude-code.
        #[arg(long)]
        provider: Option<String>,
        /// Model of the default bot.
        #[arg(long)]
        model: Option<String>,
        /// Creates no example bot: the web interface helps to make the first.
        #[arg(long, conflicts_with_all = ["provider", "model"])]
        no_bots: bool,
        /// Never asks anything, for scripts.
        #[arg(long)]
        yes: bool,
    },
    /// Runs `veloce serve` as a systemd user service.
    #[command(subcommand)]
    Service(ServiceCmd),
    /// Checks the installation.
    Doctor {
        /// Prints the results as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Removes the service and the binary; keeps the data.
    Uninstall {
        /// Also erases the veloce directory: config, bots, conversations.
        #[arg(long)]
        purge: bool,
        /// Without asking for confirmation.
        #[arg(long)]
        yes: bool,
    },
    /// Signs in to a subscription account, through its own program. Without
    /// argument: shows where each provider stands.
    Login {
        #[command(subcommand)]
        command: Option<LoginCmd>,
    },
    /// Installs a program that a provider needs, without asking anything.
    #[command(subcommand)]
    Install(InstallCmd),
    /// Manages bots.
    #[command(subcommand)]
    Bot(BotCmd),
    /// Manages providers: keys, models, custom endpoints.
    #[command(subcommand)]
    Provider(ProviderCmd),
    /// Chats with a bot.
    Chat {
        bot: Option<String>,
        /// Prints the raw event stream, one JSON per line.
        #[arg(long)]
        json: bool,
        /// Overrides the bot's profile: strict, auto, smart or yolo.
        #[arg(long, value_parser = parse_profile)]
        profile: Option<Profile>,
        /// Opens a new conversation; the others are kept.
        #[arg(long)]
        new: bool,
        /// Resumes the conversation with this number, in its folder.
        #[arg(long, conflicts_with_all = ["new", "no_folder"])]
        conv: Option<i64>,
        /// Works in the default folder instead of the current one.
        #[arg(long)]
        no_folder: bool,
        /// Working folder, instead of the current one. Consulted bots work there
        /// too.
        #[arg(long, conflicts_with_all = ["conv", "no_folder"])]
        folder: Option<std::path::PathBuf>,
    },
    /// Lists conversations, deletes one or changes its folder.
    Conv {
        #[command(subcommand)]
        command: Option<ConvCmd>,
    },
    /// Erases everything except the config, the policy and the token.
    Clean,
    /// Backs up everything, or makes a pack of bots with `--bots`.
    Export {
        file: std::path::PathBuf,
        #[arg(long, value_delimiter = ',')]
        bots: Vec<String>,
        /// Global skills to add to the pack.
        #[arg(long, value_delimiter = ',', requires = "bots")]
        skills: Vec<String>,
        /// Content of the pack: bot, memory (its memories) or full (and its
        /// conversations).
        #[arg(long, default_value = "bot", requires = "bots")]
        level: Level,
    },
    /// Restores a backup or installs a pack.
    Import {
        file: std::path::PathBuf,
        /// Without asking for confirmation.
        #[arg(long)]
        yes: bool,
        /// Working folder of the conversations of a pack.
        #[arg(long)]
        folder: Option<std::path::PathBuf>,
    },
    /// Serves conversations to interfaces (JSON-RPC).
    Serve {
        /// WebSocket listening address.
        #[arg(long, default_value = "127.0.0.1:7878")]
        listen: std::net::SocketAddr,
        /// Talks over stdin/stdout instead of opening a port.
        #[arg(long, conflicts_with = "listen")]
        stdio: bool,
    },
    /// Opens the web interface in the browser of this computer.
    Open {
        /// Port `veloce serve` listens on.
        #[arg(long, default_value_t = web::DEFAULT_PORT)]
        port: u16,
    },
    /// Connects a phone or another computer, with a QR code to scan.
    Pair {
        /// Port `veloce serve` listens on.
        #[arg(long, default_value_t = web::DEFAULT_PORT)]
        port: u16,
    },
    /// Sets up access to the web interface from elsewhere.
    #[command(subcommand)]
    Web(web::Command),
    /// Installs the latest signed release.
    Update {
        /// Checks without installing.
        #[arg(long)]
        check: bool,
    },
    /// Manages the voice of a call: what listens and what speaks.
    #[command(subcommand)]
    Voice(VoiceCmd),
    /// Browses the bots' memory.
    #[command(subcommand)]
    Memory(MemoryCmd),
    /// Browses and reverts skills.
    #[command(subcommand)]
    Skill(SkillCmd),
    /// Manages and runs rooms.
    #[command(subcommand)]
    Room(RoomCmd),
    /// Shows the tokens and dollars spent.
    Usage(usage::Args),
    /// Reverts the file writes of the last turn, in this folder.
    Undo,
    /// Prints the documentation meant for models.
    Docs,
    /// Manages translations.
    #[command(subcommand)]
    Lang(LangCmd),
    // Started by `veloce serve`, outside its service, to restart it on a new
    // binary.
    #[command(hide = true)]
    ApplyUpdate(apply::Job),
    // Started by `veloce serve`, as the other local engines of the voice.
    #[command(hide = true, name = "tinyasr")]
    TinyAsr {
        #[arg(long)]
        dir: std::path::PathBuf,
        #[arg(long)]
        port: u16,
    },
    // Started by `claude`, for the bots of the `claude-code` provider.
    #[command(hide = true)]
    McpBridge {
        #[arg(long)]
        socket: std::path::PathBuf,
        // Only tells tool sets apart in the config of a program that caches
        // the tools of its servers (Vibe): not used.
        #[arg(long)]
        tools: Option<String>,
    },
}

#[derive(Subcommand)]
enum ServiceCmd {
    /// Installs, enables and starts the service.
    Install,
    /// Stops and removes the service.
    Uninstall,
    /// Shows whether the service is installed and running.
    Status,
}

#[derive(Subcommand)]
enum InstallCmd {
    /// Claude Code, with the official installer of Anthropic (HTTPS, into
    /// ~/.local/bin, never with sudo). Does nothing if `claude` is installed.
    Claude {
        /// Installs it again even if it is already there.
        #[arg(long)]
        force: bool,
    },
    /// Mistral Vibe (`vibe` and `vibe-acp`), with the official installer of
    /// Mistral (HTTPS, `uv` into ~/.local/bin, never with sudo). Does nothing
    /// if they are installed.
    Vibe {
        /// Installs it again even if it is already there.
        #[arg(long)]
        force: bool,
    },
}

#[derive(Subcommand)]
enum LoginCmd {
    /// Claude subscription, through the installed `claude` program.
    Claude,
    /// Mistral Vibe subscription, through the installed `vibe` program.
    #[command(name = "mistral-vibe")]
    MistralVibe,
}

#[derive(Subcommand)]
enum ProviderCmd {
    /// Lists the providers and whether they are ready.
    List,
    /// Lists the models of a provider.
    Models { name: String },
    /// Saves the API key of a provider (asked, or read from stdin).
    Key { name: String },
    /// Adds a provider, such as another OpenAI-compatible endpoint.
    Add {
        name: String,
        /// Base URL of the API.
        #[arg(long)]
        url: Option<String>,
        /// openai, anthropic or gemini.
        #[arg(long, default_value = "openai")]
        kind: String,
        /// Name of the variable holding the key.
        #[arg(long)]
        key_env: Option<String>,
        /// The endpoint needs no key.
        #[arg(long, conflicts_with = "key_env")]
        no_key: bool,
        /// Header carrying the conversation id.
        #[arg(long)]
        session_header: Option<String>,
    },
    /// Removes a declared provider.
    Remove { name: String },
}

#[derive(Subcommand)]
enum VoiceCmd {
    /// Shows what listens and speaks, and the local engines.
    Status,
    /// Downloads and installs a local engine: `tinyasr`, `whisper`, `pocket` or `pocket-english`.
    Install {
        /// `tinyasr` or `whisper` (listen), `pocket` or `pocket-english` (speak).
        package: String,
    },
    /// Removes a local engine: `tinyasr`, `whisper`, `pocket` or `pocket-english`.
    Remove {
        /// `tinyasr` or `whisper` (listen), `pocket` or `pocket-english` (speak).
        package: String,
    },
}

#[derive(Subcommand)]
enum LangCmd {
    /// Lists languages and their coverage.
    List,
    /// Writes a translation file to fill in, without overwriting any.
    Template {
        /// Language code, such as `de`.
        code: String,
    },
}

#[derive(Subcommand)]
enum SkillCmd {
    /// Skills visible from this folder.
    List,
    Show {
        name: String,
    },
    /// What the latest version changed.
    Diff {
        name: String,
    },
    /// Goes back to the previous version, or to the requested one.
    Rollback {
        name: String,
        #[arg(long)]
        version: Option<usize>,
    },
}

#[derive(Subcommand)]
enum ConvCmd {
    /// Changes the working folder of a conversation.
    Folder {
        id: i64,
        #[arg(required_unless_present = "default", conflicts_with = "default")]
        folder: Option<std::path::PathBuf>,
        /// Goes back to the default folder.
        #[arg(long)]
        default: bool,
    },
    /// Permanently erases a conversation.
    Rm {
        id: i64,
        /// Without asking for confirmation.
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand)]
enum MemoryCmd {
    /// Memories of this project, of the bots and global ones.
    List,
    Search {
        query: String,
    },
    Forget {
        id: i64,
    },
}

#[derive(Subcommand)]
enum RoomCmd {
    /// Creates a room.
    New {
        name: String,
        #[arg(long, value_delimiter = ',', required = true)]
        bots: Vec<String>,
        /// mention, round_robin, free or orchestrated.
        #[arg(long, default_value = "free", value_parser = parse_mode)]
        mode: RoomMode,
        /// Lead, for `orchestrated`.
        #[arg(long)]
        lead: Option<String>,
    },
    /// Sets the bots on a task, without a human.
    Run {
        name: String,
        #[arg(long)]
        task: String,
        #[command(flatten)]
        options: RoomOptions,
    },
    /// Follows a room and takes part in it.
    Join {
        name: String,
        #[command(flatten)]
        options: RoomOptions,
    },
}

#[derive(clap::Args)]
struct RoomOptions {
    /// Cap on bot turns per message. No limit by default.
    #[arg(long)]
    max_turns: Option<usize>,
    /// Working folder of the bots, instead of the current one.
    #[arg(long)]
    folder: Option<std::path::PathBuf>,
    #[arg(long)]
    json: bool,
    #[arg(long, value_parser = parse_profile)]
    profile: Option<Profile>,
}

#[derive(Subcommand)]
enum BotCmd {
    /// Lists available bots.
    List,
    /// Creates a bot; asks for what is not given.
    New {
        name: Option<String>,
        #[arg(long)]
        provider: Option<String>,
        #[arg(long)]
        model: Option<String>,
        /// Personality, in one or a few sentences.
        #[arg(long)]
        persona: Option<String>,
        /// Allowed tools, separated by commas; `all` or `none` alone.
        #[arg(long, value_delimiter = ',')]
        tools: Option<Vec<String>>,
        /// strict, auto, smart or yolo.
        #[arg(long, value_parser = parse_profile)]
        policy: Option<Profile>,
    },
    /// Changes the provider and model of a bot.
    Model {
        name: Option<String>,
        #[arg(long)]
        provider: Option<String>,
        #[arg(long)]
        model: Option<String>,
    },
    /// Changes the settings of a bot; with no option, through a menu.
    Set {
        name: Option<String>,
        /// Personality, in one or a few sentences.
        #[arg(long)]
        persona: Option<String>,
        /// Allowed tools, separated by commas; `all` or `none` alone.
        #[arg(long, value_delimiter = ',')]
        tools: Option<Vec<String>>,
        /// strict, auto, smart or yolo.
        #[arg(long, value_parser = parse_profile)]
        policy: Option<Profile>,
        /// Model for summaries, empty for the default.
        #[arg(long)]
        light_model: Option<String>,
        /// Model that judges calls in the smart profile, empty for the default.
        #[arg(long)]
        judge_model: Option<String>,
        /// Whether the bot may create bots: true or false.
        #[arg(long)]
        can_create_bots: Option<bool>,
        /// How hard the model thinks: off, low, medium, high, max or default.
        #[arg(long, value_parser = setup::parse_reasoning)]
        reasoning: Option<setup::Level>,
    },
    /// Shows the definition of a bot.
    Show { name: String },
    /// Opens the definition of a bot in `$EDITOR`.
    Edit { name: String },
    /// Deletes a bot.
    Rm {
        name: String,
        /// Also erases its conversations and memories.
        #[arg(long, conflicts_with = "keep_data")]
        data: bool,
        /// Keeps them without asking.
        #[arg(long)]
        keep_data: bool,
        /// Without asking for confirmation.
        #[arg(long)]
        yes: bool,
    },
}

fn load() -> Result<Config> {
    let global = config::global_dir().context(t!("app.no_home"))?;
    let project = config::project_dir(&std::env::current_dir()?, &global);
    Ok(Config::load(&global, project.as_deref())?)
}

fn parse_profile(name: &str) -> Result<Profile, String> {
    match name {
        "strict" => Ok(Profile::Strict),
        "auto" => Ok(Profile::Auto),
        "smart" => Ok(Profile::Smart),
        "yolo" => Ok(Profile::Yolo),
        _ => Err(t!("app.parse.profile")),
    }
}

fn parse_mode(name: &str) -> Result<RoomMode, String> {
    match name {
        "mention" => Ok(RoomMode::Mention),
        "round_robin" => Ok(RoomMode::RoundRobin),
        "free" => Ok(RoomMode::Free),
        "orchestrated" => Ok(RoomMode::Orchestrated),
        _ => Err(t!("app.parse.mode")),
    }
}

fn team(profile: Option<Profile>) -> Result<Team> {
    let global = config::global_dir().context(t!("app.no_home"))?;
    let cwd = std::env::current_dir()?;
    let project = config::project_dir(&cwd, &global);
    let mut team = Team::new(global, project, Some(cwd.canonicalize()?));
    team.profile = profile;
    Ok(team)
}

/// Puts the team in `folder`, with the project config found there.
fn enter(team: &mut Team, folder: &std::path::Path) -> Result<()> {
    let folder = folder
        .canonicalize()
        .with_context(|| t!("app.folder.not_found", path = folder.display()))?;
    anyhow::ensure!(
        folder.is_dir(),
        t!("app.folder.not_a_folder", path = folder.display())
    );
    team.project = config::project_dir(&folder, &team.global);
    team.folder = Some(folder);
    Ok(())
}

fn block_on<T>(future: impl Future<Output = Result<T>>) -> Result<T> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let result = runtime.block_on(future);
    // Dropping the runtime would wait for blocking threads, such as the name
    // resolution of a price refresh still running in the background.
    runtime.shutdown_timeout(Duration::from_millis(100));
    result
}

fn run_room(name: &str, task: Option<String>, join: bool, options: RoomOptions) -> Result<()> {
    let mut team = team(options.profile)?;
    if let Some(folder) = &options.folder {
        enter(&mut team, folder)?;
    }
    team.open_store()?;
    let spec = team.config()?.room(name)?;
    let room = Room::new(team, spec)?
        .remember(name)?
        .max_turns(options.max_turns);
    block_on(async { chat::room(room.spawn(), task, join, options.json).await })
}

fn room(command: RoomCmd) -> Result<()> {
    match command {
        RoomCmd::New {
            name,
            bots,
            mode,
            lead,
        } => {
            let team = team(None)?;
            let root = team.project.as_ref().unwrap_or(&team.global);
            let spec = RoomSpec { bots, mode, lead };
            team.config()?.create_room(root, &name, &spec)?;
            println!(
                "{}",
                t!("app.room.created", name = name, path = root.display())
            );
            Ok(())
        }
        RoomCmd::Run {
            name,
            task,
            options,
        } => run_room(&name, Some(task), false, options),
        RoomCmd::Join { name, options } => run_room(&name, None, true, options),
    }
}

fn skill(command: SkillCmd) -> Result<()> {
    let mut team = team(None)?;
    let store = team.open_store()?;
    let skills = team.skills();
    let printable = |text: String| {
        text.chars()
            .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
            .collect::<String>()
    };
    match command {
        SkillCmd::List => {
            for s in skills.list() {
                let scope = match (s.core, s.project) {
                    (true, _) => t!("app.skill.builtin"),
                    (_, true) => t!("app.skill.project"),
                    _ => t!("app.skill.global"),
                };
                println!("{}\t{scope}\t{}", s.name, clean(&s.description));
            }
        }
        SkillCmd::Show { name } => {
            let text = skills.load(&name).map_err(anyhow::Error::msg)?;
            print!("{}", printable(text));
        }
        SkillCmd::Diff { name } => {
            let diff = skills.diff(&store, &name).map_err(anyhow::Error::msg)?;
            print!("{}", printable(diff));
        }
        SkillCmd::Rollback { name, version } => {
            let new = skills
                .rollback(&store, &name, version)
                .map_err(anyhow::Error::msg)?;
            println!("{}", t!("app.skill.restored", name = name, version = new));
        }
    }
    Ok(())
}

fn memory(command: MemoryCmd) -> Result<()> {
    let mut team = team(None)?;
    let store = team.open_store()?;
    let mut scopes = team.scopes("");
    scopes.retain(|s| !s.starts_with("bot:"));
    scopes.extend(team.config()?.bots.keys().map(|b| format!("bot:{b}")));
    let found = match command {
        MemoryCmd::List => store.list(&scopes),
        MemoryCmd::Search { query } => store.search(&query, &scopes, 20),
        MemoryCmd::Forget { id } => {
            if !store.forget(id, &scopes).map_err(anyhow::Error::msg)? {
                anyhow::bail!(t!("app.memory.not_found", id = id));
            }
            println!("{}", t!("app.memory.forgotten", id = id));
            return Ok(());
        }
    };
    let style = out::Style::detect();
    let mut rows = Vec::new();
    for m in found.map_err(anyhow::Error::msg)? {
        let pin = if m.pinned {
            format!(" {}", style.dim(&t!("app.memory.pinned")))
        } else {
            String::new()
        };
        rows.push(vec![
            style.bold(&m.id.to_string()),
            format!("{}{pin}", clean(&m.scope)),
            clean(&m.text),
        ]);
    }
    print!("{}", out::table(&rows));
    Ok(())
}

fn clean(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).collect()
}

fn server(listen: std::net::SocketAddr, stdio: bool) -> Result<()> {
    let mut team = team(None)?;
    // Each conversation brings its own folder.
    (team.folder, team.project) = (None, None);
    let store = team.open_store()?;
    // A ticket that was running when the server stopped is interrupted,
    // never replayed.
    team.tasks = Some(std::sync::Arc::new(
        veloce_core::TaskStore::open(store).map_err(anyhow::Error::msg)?,
    ));
    // A field of `config.toml` that Veloce does not know is ignored, not hidden.
    if let Ok(config) = team.config() {
        for warning in config.warnings.iter().chain(config.broken.values()) {
            eprintln!("warning: {warning}");
        }
    }
    let token = serve::token(&team.global)?;
    let token_file = team.global.join("serve.token");
    let mcp = team.mcp.clone();
    let hub = std::sync::Arc::new(Hub::new(team));
    // A goal that ran when the server stopped never starts again by itself.
    match hub.pause_goals() {
        Ok(paused) if !paused.is_empty() => {
            eprintln!("goals paused until resumed: conversations {paused:?}");
        }
        Ok(_) => {}
        Err(e) => eprintln!("goals not paused: {e}"),
    }
    // The `[[cron]]` tables of the bot files are synced into the database
    // before the watcher starts; a failure is logged, not fatal.
    if let Err(e) = hub.sync_cronjobs() {
        eprintln!("cron jobs not synced: {e}");
    }
    // Several threads: a slow tool must not freeze the other windows.
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let result = runtime.block_on(async {
        if stdio {
            serve::stdio(hub).await
        } else {
            eprintln!("token in {}", token_file.display());
            serve::listen(hub, listen, token).await
        }
    });
    // The MCP servers do not outlive Veloce.
    runtime.block_on(mcp.shutdown());
    // As in `block_on`.
    runtime.shutdown_timeout(Duration::from_millis(100));
    result
}

fn conversations() -> Result<()> {
    let store = team(None)?.open_store()?;
    let style = out::Style::detect();
    let default = format!("({})", t!("app.folder.default"));
    let mut rows = Vec::new();
    for c in store.conversations().map_err(anyhow::Error::msg)? {
        // A conversation opened then left without a message has no title.
        if !c.title.is_empty() {
            let folder = c.folder.as_deref().unwrap_or(&default);
            rows.push(vec![
                style.bold(&c.id.to_string()),
                clean(&c.bot),
                clean(folder),
                clean(&c.title),
            ]);
        }
    }
    print!("{}", out::table(&rows));
    Ok(())
}

fn set_folder(id: i64, folder: Option<std::path::PathBuf>) -> Result<()> {
    let mut team = team(None)?;
    let store = team.open_store()?;
    (team.folder, team.project) = (None, None);
    if let Some(folder) = &folder {
        enter(&mut team, folder)?;
    }
    store
        .set_folder(id, team.folder_name().as_deref())
        .map_err(anyhow::Error::msg)
}

#[allow(clippy::too_many_arguments)]
fn chat_session(
    bot: &str,
    profile: Option<Profile>,
    new: bool,
    conv: Option<i64>,
    no_folder: bool,
    folder: Option<std::path::PathBuf>,
    json: bool,
) -> Result<()> {
    let mut team = team(profile)?;
    let store = team.open_store()?;
    if no_folder {
        team.project = None;
        team.folder = None;
    }
    if let Some(folder) = &folder {
        enter(&mut team, folder)?;
    }
    let conversation = match conv {
        Some(id) => {
            let found = store.conversation(id).map_err(anyhow::Error::msg)?;
            let found = found.with_context(|| t!("app.conv.not_found", id = id))?;
            anyhow::ensure!(
                found.bot == bot,
                t!("app.conv.other_bot", id = id, bot = found.bot)
            );
            // Tools and project config follow the folder of the conversation.
            match &found.folder {
                Some(folder) => enter(&mut team, std::path::Path::new(folder))?,
                None => (team.folder, team.project) = (None, None),
            }
            found
        }
        None => team.conversation(bot, new)?,
    };
    let session = Session::resume(team.clone(), &conversation)?;
    if !json {
        let default = t!("app.folder.default");
        let folder = conversation.folder.as_deref().unwrap_or(&default);
        eprintln!(
            "{}",
            t!(
                "app.conv.header",
                id = conversation.id,
                folder = clean(folder),
                messages = session.remembered()
            )
        );
    }
    let mut session = session;
    loop {
        let exit = block_on(chat::run(session, conversation.id, json))?;
        // The session is closed by now: change the bot, then reopen.
        let changed = match exit {
            chat::Exit::Quit => return Ok(()),
            chat::Exit::Model => setup::model(&team, bot, None, None),
            chat::Exit::Settings => setup::menu(&team, bot),
        };
        // Leaving a menu with Esc must not end the chat.
        if let Err(e) = changed {
            eprintln!("{e:#}");
        }
        session = Session::resume(team.clone(), &conversation)?;
    }
}

fn named(name: Option<String>, config: &Config) -> Result<String> {
    name.map_or_else(|| setup::pick_bot(config), Ok)
}

fn bot(command: BotCmd) -> Result<()> {
    let team = team(None)?;
    let config = team.config()?;
    match command {
        BotCmd::List => {
            if config.bots.is_empty() {
                println!("{}", t!("app.bot.none"));
            }
            let style = out::Style::detect();
            let rows: Vec<Vec<String>> = config
                .bots
                .values()
                .map(|bot| {
                    let model = format!("{}/{}", bot.provider, bot.model);
                    vec![style.bold(&bot.name), model]
                })
                .collect();
            print!("{}", out::table(&rows));
            for why in config.broken.values() {
                eprintln!("{why}");
            }
        }
        BotCmd::New {
            name,
            provider,
            model,
            persona,
            tools,
            policy,
        } => setup::new_bot(
            &team,
            setup::New {
                name,
                provider,
                model,
                persona,
                tools,
                policy,
            },
        )?,
        BotCmd::Model {
            name,
            provider,
            model,
        } => {
            let name = named(name, &config)?;
            setup::model(&team, &name, provider, model)?;
        }
        BotCmd::Set {
            name,
            persona,
            tools,
            policy,
            light_model,
            judge_model,
            can_create_bots,
            reasoning,
        } => {
            let name = named(name, &config)?;
            let change = setup::Change {
                persona,
                tools,
                policy,
                light_model,
                judge_model,
                can_create_bots,
                reasoning,
            };
            setup::set(&team, &name, change)?;
        }
        BotCmd::Show { name } => setup::show(&team, &name)?,
        BotCmd::Edit { name } => {
            let file = config.bot_file(&name)?;
            let editor = std::env::var("EDITOR").unwrap_or_else(|_| "vi".into());
            // `EDITOR` may carry options, such as `code --wait`.
            let mut words = editor.split_whitespace();
            let status =
                std::process::Command::new(words.next().context(t!("app.bot.editor_empty"))?)
                    .args(words)
                    .arg(&file)
                    .status()?;
            anyhow::ensure!(status.success(), t!("app.bot.editor_failed"));
            team.config().context(t!("app.bot.invalid_file"))?;
        }
        BotCmd::Rm {
            name,
            yes,
            data,
            keep_data,
        } => {
            let file = config.bot_file(&name)?;
            if !yes && !confirm(&t!("app.bot.delete_confirm", path = file.display()))? {
                return Ok(());
            }
            // Without an explicit answer, the data is kept.
            let data = data || (!keep_data && !yes && confirm(&t!("app.bot.delete_data_confirm"))?);
            let store = Team::new(team.global.clone(), None, None).open_store()?;
            let changes = data::delete_bot(
                &team.global,
                team.project.as_deref(),
                &store,
                &name,
                data,
                &team.attachments,
            )
            .map_err(anyhow::Error::msg)?;
            changes.iter().for_each(|c| println!("{c}"));
            let message = if data {
                t!("app.bot.deleted_with_data", name = name)
            } else {
                t!("app.bot.deleted_data_kept", name = name)
            };
            println!("{message}");
        }
    }
    Ok(())
}

fn ask_line(question: &str) -> Result<String> {
    print!("{question} ");
    std::io::Write::flush(&mut std::io::stdout())?;
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer)?;
    Ok(answer.trim().to_owned())
}

fn confirm(question: &str) -> Result<bool> {
    let answer = ask_line(&t!("app.confirm.prompt", question = question))?;
    Ok(is_yes(&answer))
}

/// `y` and `yes` work in every language, as do the translated answers.
fn is_yes(answer: &str) -> bool {
    matches!(answer, "y" | "yes")
        || t!("app.confirm.answers")
            .split_whitespace()
            .any(|word| word == answer)
}

fn remove_conversation(id: i64, yes: bool) -> Result<()> {
    let mut team = team(None)?;
    let store = team.open_store()?;
    let found = store.conversation(id).map_err(anyhow::Error::msg)?;
    let found = found.with_context(|| t!("app.conv.not_found", id = id))?;
    let question = t!(
        "app.conv.delete_confirm",
        id = id,
        bot = found.bot,
        title = clean(&found.title)
    );
    if !yes && !confirm(&question)? {
        return Ok(());
    }
    store.delete_conversation(id).map_err(anyhow::Error::msg)?;
    team.attachments.forget(id);
    println!("{}", t!("app.conv.deleted", id = id));
    Ok(())
}

fn wipe() -> Result<()> {
    let mut team = team(None)?;
    let store = team.open_store()?;
    println!("{}", t!("app.clean.warning", path = team.global.display()));
    let backup = ask_line(&t!("app.clean.ask_backup"))?;
    if !backup.is_empty() {
        let path = backup_path(&backup, &team.global)?;
        Export::backup(&team.global, &store, &team.attachments)
            .and_then(|e| e.write(&path))
            .map_err(anyhow::Error::msg)?;
        println!("{}", t!("app.clean.backup_written", path = path.display()));
    }
    let word = t!("app.clean.word");
    if ask_line(&t!("app.clean.ask_word", word = word))? != word {
        println!("{}", t!("app.clean.nothing"));
        return Ok(());
    }
    data::clean(&team.global, &store, &team.attachments).map_err(anyhow::Error::msg)?;
    println!("{}", t!("app.clean.done"));
    Ok(())
}

/// Path typed at a prompt: `~` is expanded, and it must not lie inside what
/// `clean` is about to erase.
fn backup_path(typed: &str, global: &std::path::Path) -> Result<std::path::PathBuf> {
    let path = match (typed.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) => std::path::PathBuf::from(home).join(rest),
        _ => std::path::PathBuf::from(typed),
    };
    let parent = std::path::absolute(&path)?;
    let parent = parent.parent().context(t!("app.clean.invalid_path"))?;
    let parent = parent
        .canonicalize()
        .with_context(|| t!("app.folder.not_found", path = parent.display()))?;
    let global = global.canonicalize()?;
    anyhow::ensure!(
        !parent.starts_with(&global),
        t!("app.clean.choose_outside", path = global.display())
    );
    Ok(path)
}

fn export(
    file: std::path::PathBuf,
    bots: Vec<String>,
    skills: Vec<String>,
    level: Level,
) -> Result<()> {
    let mut team = team(None)?;
    let store = team.open_store()?;
    let export = if bots.is_empty() {
        Export::backup(&team.global, &store, &team.attachments)
    } else {
        Export::pack(&team.global, &store, &bots, &skills, level)
    };
    export
        .and_then(|e| e.write(&file))
        .map_err(anyhow::Error::msg)?;
    let style = out::Style::detect();
    let ok = style.symbol(out::Tone::Ok);
    println!("{ok} {}", t!("app.export.written", path = file.display()));
    if bots.is_empty() || level == Level::Full {
        println!("  {}", t!("app.export.conversations"));
    } else if level == Level::Memory {
        println!("  {}", t!("app.export.memories"));
    }
    Ok(())
}

fn import(file: std::path::PathBuf, yes: bool, folder: Option<std::path::PathBuf>) -> Result<()> {
    let mut team = team(None)?;
    let store = team.open_store()?;
    let prepared = Export::read(&file)
        .and_then(|e| Import::prepare(&team.global, &store, e, folder.as_deref()))
        .map_err(anyhow::Error::msg)?;
    // The file may come from a third party: no control characters on screen.
    let printable = |text: &str| {
        text.chars()
            .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
            .collect::<String>()
    };
    for path in prepared.files.keys() {
        println!("  + {path}");
    }
    for note in &prepared.notes {
        println!("{}", printable(note));
    }
    if !yes && !confirm(&t!("app.import.confirm"))? {
        return Ok(());
    }
    prepared
        .apply(&team.global, &store, &team.attachments)
        .map_err(anyhow::Error::msg)?;
    let ok = out::Style::detect().symbol(out::Tone::Ok);
    println!("{ok} {}", t!("app.import.done"));
    Ok(())
}

fn lang(command: LangCmd) -> Result<()> {
    let global = config::global_dir().context(t!("app.no_home"))?;
    let dir = global.join("locales");
    match command {
        LangCmd::List => {
            for l in veloce_i18n::languages(Some(&dir)) {
                let mark = if l.code == veloce_i18n::language() {
                    '*'
                } else {
                    ' '
                };
                let percent = l.translated * 100 / l.total.max(1);
                println!(
                    "{mark} {}\t{}/{} ({percent}%)",
                    l.code, l.translated, l.total
                );
            }
        }
        LangCmd::Template { code } => {
            // The code becomes a file name, and only such codes are loaded.
            anyhow::ensure!(
                (2..=3).contains(&code.len()) && code.chars().all(|c| c.is_ascii_lowercase()),
                t!("app.lang.invalid_code", code = clean(&code))
            );
            std::fs::create_dir_all(&dir)?;
            let path = dir.join(format!("{code}.toml"));
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
                .with_context(|| t!("app.lang.not_written", path = path.display()))?;
            std::io::Write::write_all(&mut file, veloce_i18n::template().as_bytes())?;
            println!("{}", t!("app.lang.written", path = path.display()));
        }
    }
    Ok(())
}

/// Sets the language before anything is shown, the help included. `serve` talks
/// to programs: it leaves the language unset, which means English.
fn init_language() {
    if std::env::args_os().nth(1).is_some_and(|a| a == "serve") {
        return;
    }
    let global = config::global_dir();
    // A missing or broken config must not stop `--help` or `init`.
    let lang = global
        .as_deref()
        .and_then(|g| Config::load(g, None).ok()?.lang);
    let dir = global.map(|g| g.join("locales"));
    if let Some(warning) = veloce_i18n::init(lang.as_deref(), dir.as_deref()) {
        eprintln!("{warning}");
    }
}

/// Key of the help of a command (`cli.room.new`) in the translations.
fn about_key(path: &str) -> &str {
    if path == "cli" { "cli.about" } else { path }
}

/// Replaces the English help with the translation, where there is one.
fn localize(mut command: clap::Command, path: &str) -> clap::Command {
    if let Some(about) = veloce_i18n::translation(about_key(path)) {
        command = command.about(about).long_about(None);
    }
    command = command.mut_args(|arg| {
        match veloce_i18n::translation(&format!("{path}.{}", arg.get_id())) {
            Some(help) => arg.help(help).long_help(None),
            None => arg,
        }
    });
    let names: Vec<String> = command
        .get_subcommands()
        .map(|c| c.get_name().to_owned())
        .collect();
    for name in names {
        let path = format!("{path}.{name}");
        command = command.mut_subcommand(name, |sub| localize(sub, &path));
    }
    command
}

/// `init`, asking for the provider of a first bot when someone is there.
fn initialise(
    mut provider: Option<String>,
    mut model: Option<String>,
    no_bots: bool,
    yes: bool,
) -> Result<()> {
    let global = config::global_dir().context(t!("app.no_home"))?;
    let first = !global.join("bots/atlas.toml").exists();
    if first && !no_bots && !yes && provider.is_none() && model.is_none() && setup::interactive() {
        let config = Config::load(&global, None)?;
        let name = setup::pick_provider(&config, Some("anthropic"))?;
        model = Some(setup::pick_model(&config, &name, None)?);
        provider = Some(name);
    }
    init::run(
        &global,
        init::Options {
            provider,
            model,
            no_bots,
            yes,
        },
    )
}

fn main() -> Result<()> {
    // The bridge only copies bytes, and the update only moves files: neither
    // needs the keys or the language.
    let internal = |a: std::ffi::OsString| a == "mcp-bridge" || a == "apply-update";
    if !std::env::args_os().nth(1).is_some_and(internal) {
        // Before any thread exists: it sets environment variables.
        if let Some(global) = config::global_dir() {
            envfile::load(&global)?;
        }
        init_language();
    }
    let matches = localize(Cli::command(), "cli").get_matches();
    let cli = Cli::from_arg_matches(&matches).unwrap_or_else(|e| e.exit());
    match cli.command {
        Cmd::Init {
            provider,
            model,
            no_bots,
            yes,
        } => initialise(provider, model, no_bots, yes),
        Cmd::Service(ServiceCmd::Install) => service::install(),
        Cmd::Service(ServiceCmd::Uninstall) => service::uninstall(),
        Cmd::Service(ServiceCmd::Status) => service::status(),
        Cmd::Doctor { json } => doctor::run(json),
        Cmd::Usage(args) => usage::run(args),
        Cmd::Uninstall { purge, yes } => uninstall::run(purge, yes),
        Cmd::Login {
            command: Some(LoginCmd::Claude),
        } => login::claude(),
        Cmd::Login {
            command: Some(LoginCmd::MistralVibe),
        } => login::vibe(),
        Cmd::Login { command: None } => login::status(),
        Cmd::Install(InstallCmd::Claude { force }) => {
            install::program(install::Program::Claude, force)
        }
        Cmd::Install(InstallCmd::Vibe { force }) => install::program(install::Program::Vibe, force),
        Cmd::Bot(command) => bot(command),
        Cmd::Undo => {
            let global = config::global_dir().context(t!("app.no_home"))?;
            let workspace = std::env::current_dir()?.canonicalize()?;
            match Checkpoints::new(&global, &workspace).undo()? {
                None => println!("{}", t!("app.undo.nothing")),
                Some(undone) => {
                    for path in undone.restored {
                        println!("{}", t!("app.undo.restored", path = path.display()));
                    }
                    for skipped in undone.skipped {
                        let path = skipped.path.display();
                        println!("{}", t!("app.undo.kept", path = path));
                        if let Some(copy) = skipped.copy {
                            println!("{}", t!("app.undo.copy", path = copy.display()));
                        }
                    }
                }
            }
            Ok(())
        }
        Cmd::Lang(command) => lang(command),
        Cmd::McpBridge { socket, .. } => mcp_bridge::run(&socket),
        Cmd::TinyAsr { dir, port } => voice::tinyasr::run(&dir, port),
        Cmd::ApplyUpdate(job) => {
            apply::apply(&job, &mut apply::Systemd::new(job.listen));
            Ok(())
        }
        Cmd::Voice(VoiceCmd::Status) => voice::cli::status(),
        Cmd::Voice(VoiceCmd::Install { package }) => voice::cli::install(&package),
        Cmd::Voice(VoiceCmd::Remove { package }) => voice::cli::remove(&package),
        Cmd::Room(command) => room(command),
        Cmd::Memory(command) => memory(command),
        Cmd::Skill(command) => skill(command),
        Cmd::Docs => {
            print!("{}", veloce_core::docs::reference());
            Ok(())
        }
        Cmd::Conv { command: None } => conversations(),
        Cmd::Conv {
            command: Some(ConvCmd::Rm { id, yes }),
        } => remove_conversation(id, yes),
        Cmd::Conv {
            command: Some(ConvCmd::Folder { id, folder, .. }),
        } => set_folder(id, folder),
        Cmd::Clean => wipe(),
        Cmd::Export {
            file,
            bots,
            skills,
            level,
        } => export(file, bots, skills, level),
        Cmd::Import { file, yes, folder } => import(file, yes, folder),
        Cmd::Serve { listen, stdio } => server(listen, stdio),
        Cmd::Open { port } => web::open(port),
        Cmd::Pair { port } => web::pair(port),
        Cmd::Web(command) => web::run(command),
        Cmd::Update { check } => {
            let config = load()?.update;
            block_on(update::run(config, check))
        }
        Cmd::Chat {
            bot,
            json,
            profile,
            new,
            conv,
            no_folder,
            folder,
        } => {
            let bot = match bot {
                Some(bot) => bot,
                None => setup::pick_bot(&load()?)?,
            };
            chat_session(&bot, profile, new, conv, no_folder, folder, json)
        }
        Cmd::Provider(ProviderCmd::List) => setup::providers(),
        Cmd::Provider(ProviderCmd::Models { name }) => setup::models(&name),
        Cmd::Provider(ProviderCmd::Key { name }) => setup::key(&name),
        Cmd::Provider(ProviderCmd::Add {
            name,
            url,
            kind,
            key_env,
            no_key,
            session_header,
        }) => setup::add_provider(setup::Custom {
            name,
            url,
            kind,
            key_env,
            no_key,
            session_header,
        }),
        Cmd::Provider(ProviderCmd::Remove { name }) => setup::remove_provider(&name),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    /// Keys under `cli.` that `localize` looks up, for what has an English help.
    fn help_keys(command: &clap::Command, path: &str, out: &mut BTreeSet<String>) {
        if command.get_about().is_some() {
            out.insert(about_key(path).to_owned());
        }
        for arg in command.get_arguments().filter(|a| a.get_help().is_some()) {
            out.insert(format!("{path}.{}", arg.get_id()));
        }
        for sub in command.get_subcommands() {
            help_keys(sub, &format!("{path}.{}", sub.get_name()), out);
        }
    }

    #[test]
    fn french_help_matches_the_commands() {
        let mut expected = BTreeSet::new();
        help_keys(&Cli::command(), "cli", &mut expected);
        let found: BTreeSet<String> = veloce_i18n::embedded("fr")
            .into_keys()
            .filter(|k| k.starts_with("cli."))
            .collect();
        assert_eq!(found, expected);
    }

    /// A command added without being documented makes the tests fail.
    #[test]
    fn every_command_is_documented() {
        let docs = veloce_core::docs::reference();
        let cli = Cli::command();
        for command in cli.get_subcommands().filter(|c| !c.is_hide_set()) {
            let name = format!("veloce {}", command.get_name());
            assert!(docs.contains(&name), "{name}");
            for sub in command.get_subcommands() {
                let name = format!("{name} {}", sub.get_name());
                assert!(docs.contains(&name), "{name}");
            }
        }
    }

    #[test]
    fn leaving_does_not_wait_for_a_blocked_background_task() {
        let start = std::time::Instant::now();
        block_on(async {
            // Name resolution runs like this, under a task nobody waits for.
            let (started, running) = tokio::sync::oneshot::channel();
            tokio::task::spawn_blocking(move || {
                let _ = started.send(());
                std::thread::sleep(Duration::from_secs(10));
            });
            Ok(running.await?)
        })
        .unwrap();
        assert!(start.elapsed() < Duration::from_secs(5));
    }
}
