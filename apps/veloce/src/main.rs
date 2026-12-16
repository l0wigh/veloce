mod chat;
mod init;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use veloce_core::{Config, config};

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
    },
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
        Cmd::Chat { bot, json } => {
            let config = load()?;
            let bot = config.bot(&bot)?.clone();
            let persona = config.persona(&bot)?;
            let provider = config.provider(&bot.provider)?;
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(chat::run(
                    veloce_core::Session::new(bot, &persona, provider),
                    json,
                ))
        }
    }
}
