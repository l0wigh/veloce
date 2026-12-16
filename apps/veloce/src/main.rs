mod chat;
mod init;

use anyhow::{Context as _, Result};
use clap::{Parser, Subcommand};
use veloce_core::{Config, Room, RoomMode, RoomSpec, Session, Team, config};
use veloce_policy::Checkpoints;
use veloce_proto::Profile;

#[derive(Parser)]
#[command(name = "veloce", version, about = "Harnais IA multi-bots")]
struct Cli {
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Crée la configuration globale et des bots d'exemple.
    Init,
    /// Gère les bots.
    #[command(subcommand)]
    Bot(BotCmd),
    /// Discute avec un bot.
    Chat {
        bot: String,
        /// Sort le flux d'événements brut, un JSON par ligne.
        #[arg(long)]
        json: bool,
        /// Remplace le profil du bot : strict, auto ou yolo.
        #[arg(long, value_parser = parse_profile)]
        profile: Option<Profile>,
    },
    /// Gère et anime les salons.
    #[command(subcommand)]
    Room(RoomCmd),
    /// Annule les écritures de fichiers du dernier tour, dans ce dossier.
    Undo,
}

#[derive(Subcommand)]
enum RoomCmd {
    /// Crée un salon.
    New {
        name: String,
        #[arg(long, value_delimiter = ',', required = true)]
        bots: Vec<String>,
        /// mention, round_robin, free ou orchestrated.
        #[arg(long, default_value = "free", value_parser = parse_mode)]
        mode: RoomMode,
        /// Chef, pour `orchestrated`.
        #[arg(long)]
        lead: Option<String>,
    },
    /// Lance les bots sur une tâche, sans humain.
    Run {
        name: String,
        #[arg(long)]
        task: String,
        #[command(flatten)]
        options: RoomOptions,
    },
    /// Suit un salon et y intervient.
    Join {
        name: String,
        #[command(flatten)]
        options: RoomOptions,
    },
}

#[derive(clap::Args)]
struct RoomOptions {
    /// Plafond de tours de bots par message. Sans limite par défaut.
    #[arg(long)]
    max_turns: Option<usize>,
    #[arg(long)]
    json: bool,
    #[arg(long, value_parser = parse_profile)]
    profile: Option<Profile>,
}

#[derive(Subcommand)]
enum BotCmd {
    /// Liste les bots disponibles.
    List,
}

fn load() -> Result<Config> {
    let global = config::global_dir().context("HOME introuvable ; définir VELOCE_HOME")?;
    let project = config::project_dir(&std::env::current_dir()?, &global);
    Ok(Config::load(&global, project.as_deref())?)
}

fn parse_profile(name: &str) -> Result<Profile, String> {
    match name {
        "strict" => Ok(Profile::Strict),
        "auto" => Ok(Profile::Auto),
        "yolo" => Ok(Profile::Yolo),
        _ => Err("strict, auto ou yolo".into()),
    }
}

fn parse_mode(name: &str) -> Result<RoomMode, String> {
    match name {
        "mention" => Ok(RoomMode::Mention),
        "round_robin" => Ok(RoomMode::RoundRobin),
        "free" => Ok(RoomMode::Free),
        "orchestrated" => Ok(RoomMode::Orchestrated),
        _ => Err("mention, round_robin, free ou orchestrated".into()),
    }
}

fn team(profile: Option<Profile>) -> Result<Team> {
    let global = config::global_dir().context("HOME introuvable ; définir VELOCE_HOME")?;
    let cwd = std::env::current_dir()?;
    let project = config::project_dir(&cwd, &global);
    let mut team = Team::new(global, project, cwd.canonicalize()?);
    team.profile = profile;
    Ok(team)
}

fn block_on<T>(future: impl Future<Output = Result<T>>) -> Result<T> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(future)
}

fn run_room(name: &str, task: Option<String>, join: bool, options: RoomOptions) -> Result<()> {
    let team = team(options.profile)?;
    let spec = team.config()?.room(name)?;
    let room = Room::new(team, spec)?.max_turns(options.max_turns);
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
            println!("Salon {name} créé dans {}", root.display());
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

fn main() -> Result<()> {
    match Cli::parse().command {
        Cmd::Init => init::run(&config::global_dir().context("HOME introuvable")?),
        Cmd::Bot(BotCmd::List) => {
            let config = load()?;
            if config.bots.is_empty() {
                println!("Aucun bot. Lancer `veloce init`.");
            }
            for bot in config.bots.values() {
                println!("{}\t{}/{}", bot.name, bot.provider, bot.model);
            }
            Ok(())
        }
        Cmd::Undo => {
            let global = config::global_dir().context("HOME introuvable")?;
            let workspace = std::env::current_dir()?.canonicalize()?;
            match Checkpoints::new(&global, &workspace).undo()? {
                None => println!("Rien à annuler dans ce dossier."),
                Some(undone) => {
                    for path in undone.restored {
                        println!("restauré  {}", path.display());
                    }
                    for path in undone.skipped {
                        println!("conservé (modifié depuis)  {}", path.display());
                    }
                }
            }
            Ok(())
        }
        Cmd::Room(command) => room(command),
        Cmd::Chat { bot, json, profile } => {
            let session = Session::from_team(team(profile)?, &bot)?;
            block_on(chat::run(session, json))
        }
    }
}
