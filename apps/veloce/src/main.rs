mod chat;
mod init;
mod serve;
mod update;

use anyhow::{Context as _, Result};
use clap::{Parser, Subcommand};
use veloce_core::data::{self, Export, Import, Level};
use veloce_core::hub::Hub;
use veloce_core::{Config, MemoryStore, Room, RoomMode, RoomSpec, Session, Team, config};
use veloce_policy::Checkpoints;
use veloce_proto::{BotSpec, Profile};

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
        /// Remplace le profil du bot : strict, auto, smart ou yolo.
        #[arg(long, value_parser = parse_profile)]
        profile: Option<Profile>,
        /// Ouvre une nouvelle conversation ; les autres sont conservées.
        #[arg(long)]
        new: bool,
        /// Reprend la conversation de ce numéro, dans son dossier.
        #[arg(long, conflicts_with_all = ["new", "no_folder"])]
        conv: Option<i64>,
        /// Travaille dans le dossier par défaut plutôt que dans le dossier courant.
        #[arg(long)]
        no_folder: bool,
        /// Dossier de travail, au lieu du dossier courant. Les bots sollicités
        /// y travaillent aussi.
        #[arg(long, conflicts_with_all = ["conv", "no_folder"])]
        folder: Option<std::path::PathBuf>,
    },
    /// Liste les conversations, en supprime une ou change son dossier.
    Conv {
        #[command(subcommand)]
        command: Option<ConvCmd>,
    },
    /// Efface tout sauf la config, la policy et le jeton.
    Clean,
    /// Sauvegarde tout, ou fait un pack de bots avec `--bots`.
    Export {
        file: std::path::PathBuf,
        #[arg(long, value_delimiter = ',')]
        bots: Vec<String>,
        /// Skills globaux à joindre au pack.
        #[arg(long, value_delimiter = ',', requires = "bots")]
        skills: Vec<String>,
        /// Contenu du pack : bot, memoire (ses souvenirs) ou complet (et ses
        /// conversations).
        #[arg(long, default_value = "bot", requires = "bots")]
        level: Level,
    },
    /// Restaure une sauvegarde ou installe un pack.
    Import {
        file: std::path::PathBuf,
        /// Sans demander confirmation.
        #[arg(long)]
        yes: bool,
        /// Dossier de travail des conversations d'un pack.
        #[arg(long)]
        folder: Option<std::path::PathBuf>,
    },
    /// Sert les conversations aux interfaces (JSON-RPC).
    Serve {
        /// Adresse d'écoute WebSocket.
        #[arg(long, default_value = "127.0.0.1:7878")]
        listen: std::net::SocketAddr,
        /// Parle sur stdin/stdout au lieu d'ouvrir un port.
        #[arg(long, conflicts_with = "listen")]
        stdio: bool,
    },
    /// Installe la dernière version signée.
    Update {
        /// Vérifie sans installer.
        #[arg(long)]
        check: bool,
    },
    /// Consulte la mémoire des bots.
    #[command(subcommand)]
    Memory(MemoryCmd),
    /// Consulte et annule les skills.
    #[command(subcommand)]
    Skill(SkillCmd),
    /// Gère et anime les salons.
    #[command(subcommand)]
    Room(RoomCmd),
    /// Annule les écritures de fichiers du dernier tour, dans ce dossier.
    Undo,
    /// Affiche la documentation destinée aux modèles.
    Docs,
}

/// Embarquée, pour qu'un agent l'obtienne sans le dépôt.
const DOCS: &str = include_str!("../../../docs/LLM.md");

#[derive(Subcommand)]
enum SkillCmd {
    /// Skills visibles depuis ce dossier.
    List,
    Show {
        name: String,
    },
    /// Ce que la dernière version a changé.
    Diff {
        name: String,
    },
    /// Revient à la version précédente, ou à celle demandée.
    Rollback {
        name: String,
        #[arg(long)]
        version: Option<usize>,
    },
}

#[derive(Subcommand)]
enum ConvCmd {
    /// Change le dossier de travail d'une conversation.
    Folder {
        id: i64,
        #[arg(required_unless_present = "default", conflicts_with = "default")]
        folder: Option<std::path::PathBuf>,
        /// Revient au dossier par défaut.
        #[arg(long)]
        default: bool,
    },
    /// Efface définitivement une conversation.
    Rm {
        id: i64,
        /// Sans demander confirmation.
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand)]
enum MemoryCmd {
    /// Souvenirs de ce projet, des bots et globaux.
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
    /// Dossier de travail des bots, au lieu du dossier courant.
    #[arg(long)]
    folder: Option<std::path::PathBuf>,
    #[arg(long)]
    json: bool,
    #[arg(long, value_parser = parse_profile)]
    profile: Option<Profile>,
}

#[derive(Subcommand)]
enum BotCmd {
    /// Liste les bots disponibles.
    List,
    /// Crée un bot.
    New {
        name: String,
        #[arg(long)]
        provider: String,
        #[arg(long)]
        model: String,
        /// Personnalité, en une ou quelques phrases.
        #[arg(long, default_value = "")]
        persona: String,
        /// Outils autorisés, séparés par des virgules.
        #[arg(long, value_delimiter = ',')]
        tools: Vec<String>,
    },
    /// Ouvre la définition d'un bot dans `$EDITOR`.
    Edit { name: String },
    /// Supprime un bot.
    Rm {
        name: String,
        /// Efface aussi ses conversations et souvenirs.
        #[arg(long, conflicts_with = "keep_data")]
        data: bool,
        /// Les conserve sans le demander.
        #[arg(long)]
        keep_data: bool,
        /// Sans demander confirmation.
        #[arg(long)]
        yes: bool,
    },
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
        "smart" => Ok(Profile::Smart),
        "yolo" => Ok(Profile::Yolo),
        _ => Err("strict, auto, smart ou yolo".into()),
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
    let mut team = Team::new(global, project, Some(cwd.canonicalize()?));
    team.profile = profile;
    Ok(team)
}

/// Place l'équipe dans `folder`, avec la config de projet qui s'y trouve.
fn enter(team: &mut Team, folder: &std::path::Path) -> Result<()> {
    let folder = folder
        .canonicalize()
        .with_context(|| format!("dossier {} introuvable", folder.display()))?;
    anyhow::ensure!(folder.is_dir(), "{} n'est pas un dossier", folder.display());
    team.project = config::project_dir(&folder, &team.global);
    team.folder = Some(folder);
    Ok(())
}

fn block_on<T>(future: impl Future<Output = Result<T>>) -> Result<T> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(future)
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
                    (true, _) => "intégré",
                    (_, true) => "projet",
                    _ => "global",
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
            println!("{name} : restauré (version {new})");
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
                anyhow::bail!("souvenir {id} introuvable ici");
            }
            println!("Oublié : {id}");
            return Ok(());
        }
    };
    for m in found.map_err(anyhow::Error::msg)? {
        let pin = if m.pinned { " (épinglé)" } else { "" };
        let text: String = m.text.chars().filter(|c| !c.is_control()).collect();
        println!("{}\t{}{pin}\t{text}", m.id, m.scope);
    }
    Ok(())
}

fn clean(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).collect()
}

fn server(listen: std::net::SocketAddr, stdio: bool) -> Result<()> {
    let mut team = team(None)?;
    // Chaque conversation apporte son dossier.
    (team.folder, team.project) = (None, None);
    team.open_store()?;
    let token = serve::token(&team.global)?;
    let token_file = team.global.join("serve.token");
    let hub = std::sync::Arc::new(Hub::new(team));
    // Plusieurs threads : un outil lent ne doit pas figer les autres fenêtres.
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?
        .block_on(async {
            if stdio {
                serve::stdio(hub).await
            } else {
                eprintln!("jeton dans {}", token_file.display());
                serve::listen(hub, listen, token).await
            }
        })
}

fn conversations() -> Result<()> {
    let store = team(None)?.open_store()?;
    for c in store.conversations().map_err(anyhow::Error::msg)? {
        // Une conversation ouverte puis quittée sans message n'a pas de titre.
        if !c.title.is_empty() {
            let folder = c.folder.as_deref().unwrap_or("(dossier par défaut)");
            println!(
                "{}\t{}\t{}\t{}",
                c.id,
                c.bot,
                clean(folder),
                clean(&c.title)
            );
        }
    }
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
            let found = found.with_context(|| format!("conversation {id} introuvable"))?;
            anyhow::ensure!(
                found.bot == bot,
                "la conversation {id} est celle du bot {}",
                found.bot
            );
            // Les outils et la config projet suivent le dossier de la conversation.
            match &found.folder {
                Some(folder) => enter(&mut team, std::path::Path::new(folder))?,
                None => (team.folder, team.project) = (None, None),
            }
            found
        }
        None => team.conversation(bot, new)?,
    };
    let session = Session::resume(team, &conversation)?;
    if !json {
        let folder = conversation
            .folder
            .as_deref()
            .unwrap_or("dossier par défaut");
        eprintln!(
            "(conversation {} ; {} ; {} messages)",
            conversation.id,
            clean(folder),
            session.remembered()
        );
    }
    block_on(chat::run(session, conversation.id, json))
}

fn bot(command: BotCmd) -> Result<()> {
    let team = team(None)?;
    let config = team.config()?;
    match command {
        BotCmd::List => {
            if config.bots.is_empty() {
                println!("Aucun bot. Lancer `veloce init`.");
            }
            for bot in config.bots.values() {
                println!("{}\t{}/{}", bot.name, bot.provider, bot.model);
            }
        }
        BotCmd::New {
            name,
            provider,
            model,
            persona,
            tools,
        } => {
            anyhow::ensure!(
                config.providers.contains_key(&provider),
                "provider inconnu : {provider}"
            );
            let spec = BotSpec {
                persona: Some(name.clone()),
                name,
                provider,
                model,
                max_tokens: None,
                tools,
                policy: Profile::default(),
                judge_model: None,
                can_create_bots: false,
                parent: None,
                context_window: None,
                light_model: None,
                reflect_every: None,
            };
            let root = team.project.as_ref().unwrap_or(&team.global);
            config.create_bot(root, &spec, &persona)?;
            println!("Bot {} créé dans {}", spec.name, root.display());
        }
        BotCmd::Edit { name } => {
            let file = config.bot_file(&name)?;
            let editor = std::env::var("EDITOR").unwrap_or_else(|_| "vi".into());
            // `EDITOR` peut porter des options, comme `code --wait`.
            let mut words = editor.split_whitespace();
            let status = std::process::Command::new(words.next().context("EDITOR vide")?)
                .args(words)
                .arg(&file)
                .status()?;
            anyhow::ensure!(status.success(), "l'éditeur a échoué");
            team.config()
                .context("le fichier est invalide : relancer `veloce bot edit`")?;
        }
        BotCmd::Rm {
            name,
            yes,
            data,
            keep_data,
        } => {
            let file = config.bot_file(&name)?;
            if !yes && !confirm(&format!("Supprimer {} ?", file.display()))? {
                return Ok(());
            }
            // Sans réponse explicite, les données sont conservées.
            let data = data
                || (!keep_data
                    && !yes
                    && confirm("Effacer aussi ses conversations et souvenirs ?")?);
            let store = Team::new(team.global.clone(), None, None).open_store()?;
            let changes =
                data::delete_bot(&team.global, team.project.as_deref(), &store, &name, data)
                    .map_err(anyhow::Error::msg)?;
            changes.iter().for_each(|c| println!("{c}"));
            let kept = if data {
                "et ses données"
            } else {
                "(données conservées)"
            };
            println!("Bot {name} supprimé {kept}.");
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
    let answer = ask_line(&format!("{question} [o/N]"))?;
    Ok(matches!(answer.as_str(), "o" | "oui" | "y" | "yes"))
}

fn remove_conversation(id: i64, yes: bool) -> Result<()> {
    let store = team(None)?.open_store()?;
    let found = store.conversation(id).map_err(anyhow::Error::msg)?;
    let found = found.with_context(|| format!("conversation {id} introuvable"))?;
    let question = format!(
        "Effacer définitivement la conversation {id} ({}, « {} ») ?",
        found.bot,
        clean(&found.title)
    );
    if !yes && !confirm(&question)? {
        return Ok(());
    }
    store.delete_conversation(id).map_err(anyhow::Error::msg)?;
    println!("Conversation {id} effacée.");
    Ok(())
}

fn wipe() -> Result<()> {
    let mut team = team(None)?;
    let store = team.open_store()?;
    println!(
        "Tout sera effacé dans {} : bots, personas, salons, skills, souvenirs, \
         conversations et points d'undo. La config et la policy restent.",
        team.global.display()
    );
    let backup = ask_line("Sauvegarder d'abord ? Chemin du fichier, ou Entrée pour aucun :")?;
    if !backup.is_empty() {
        let path = backup_path(&backup, &team.global)?;
        Export::backup(&team.global, &store)
            .and_then(|e| e.write(&path))
            .map_err(anyhow::Error::msg)?;
        println!("Sauvegarde écrite : {}", path.display());
    }
    if ask_line("Taper « effacer » pour confirmer :")? != "effacer" {
        println!("Rien n'a été effacé.");
        return Ok(());
    }
    data::clean(&team.global, &store).map_err(anyhow::Error::msg)?;
    println!("Effacé. `veloce init` recrée les bots d'exemple.");
    Ok(())
}

/// Chemin tapé à une invite : `~` est développé, et il ne doit pas se trouver
/// dans ce que `clean` va effacer.
fn backup_path(typed: &str, global: &std::path::Path) -> Result<std::path::PathBuf> {
    let path = match (typed.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) => std::path::PathBuf::from(home).join(rest),
        _ => std::path::PathBuf::from(typed),
    };
    let parent = std::path::absolute(&path)?;
    let parent = parent.parent().context("chemin invalide")?;
    let parent = parent
        .canonicalize()
        .with_context(|| format!("dossier {} introuvable", parent.display()))?;
    let global = global.canonicalize()?;
    anyhow::ensure!(
        !parent.starts_with(&global),
        "choisir un dossier hors de {}",
        global.display()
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
        Export::backup(&team.global, &store)
    } else {
        Export::pack(&team.global, &store, &bots, &skills, level)
    };
    export
        .and_then(|e| e.write(&file))
        .map_err(anyhow::Error::msg)?;
    println!("Écrit : {}", file.display());
    if bots.is_empty() || level == Level::Full {
        println!("Ce fichier contient des conversations, non chiffrées.");
    } else if level == Level::Memory {
        println!(
            "Ce fichier contient des souvenirs, non chiffrés : à relire avant de le partager."
        );
    }
    Ok(())
}

fn import(file: std::path::PathBuf, yes: bool, folder: Option<std::path::PathBuf>) -> Result<()> {
    let mut team = team(None)?;
    let store = team.open_store()?;
    let prepared = Export::read(&file)
        .and_then(|e| Import::prepare(&team.global, &store, e, folder.as_deref()))
        .map_err(anyhow::Error::msg)?;
    // Le fichier peut venir d'un tiers : pas de caractères de contrôle à l'écran.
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
    if !yes && !confirm("Importer ?")? {
        return Ok(());
    }
    prepared
        .apply(&team.global, &store)
        .map_err(anyhow::Error::msg)?;
    println!("Importé.");
    Ok(())
}

fn main() -> Result<()> {
    match Cli::parse().command {
        Cmd::Init => init::run(&config::global_dir().context("HOME introuvable")?),
        Cmd::Bot(command) => bot(command),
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
        Cmd::Memory(command) => memory(command),
        Cmd::Skill(command) => skill(command),
        Cmd::Docs => {
            print!("{DOCS}");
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
        } => chat_session(&bot, profile, new, conv, no_folder, folder, json),
    }
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;

    /// Une commande ajoutée sans être documentée fait échouer les tests.
    #[test]
    fn every_command_is_documented() {
        let cli = Cli::command();
        for command in cli.get_subcommands() {
            let name = format!("veloce {}", command.get_name());
            assert!(DOCS.contains(&name), "{name}");
            for sub in command.get_subcommands() {
                let name = format!("{name} {}", sub.get_name());
                assert!(DOCS.contains(&name), "{name}");
            }
        }
    }
}
