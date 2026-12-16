mod chat;
mod init;

use anyhow::{Context as _, Result};
use clap::{Parser, Subcommand};
use veloce_core::{Config, config};
use veloce_policy::Checkpoints;
use veloce_proto::Profile;
use veloce_tools::{Context, builtins};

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
    /// Annule les écritures de fichiers du dernier tour, dans ce dossier.
    Undo,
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
        Cmd::Chat { bot, json, profile } => {
            let config = load()?;
            let bot = config.bot(&bot)?.clone();
            let persona = config.persona(&bot)?;
            let provider = config.provider(&bot.provider)?;
            let tools = builtins(&bot.tools).map_err(anyhow::Error::msg)?;
            let workspace = std::env::current_dir()?.canonicalize()?;
            let private = config::global_dir().context("HOME introuvable")?;
            let policy = config.policy(profile.unwrap_or(bot.policy), workspace.clone())?;
            let context = Context {
                checkpoints: Checkpoints::new(&private, &workspace),
                workspace,
                private,
            };
            let session = veloce_core::Session::new(bot, &persona, provider)
                .with_tools(tools, policy, context);
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(chat::run(session, json))
        }
    }
}
