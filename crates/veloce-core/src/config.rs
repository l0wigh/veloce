//! Configuration : global `~/.veloce/`, surchargé par `<projet>/.veloce/`.
//!
//! Sécurité : les providers ne sont lus que dans la config globale. Sinon un
//! dépôt cloné pourrait rediriger une clé API vers son propre serveur.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use veloce_policy::Policy;
use veloce_proto::{BotSpec, Profile};
use veloce_providers::{Anthropic, Gemini, MockProvider, OpenAiCompat, Provider, ProviderError};

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("lecture de {path} : {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{path} : {source}")]
    Parse {
        path: PathBuf,
        source: Box<toml::de::Error>,
    },
    #[error("nom invalide « {0} » (lettres, chiffres, - et _ uniquement)")]
    InvalidName(String),
    #[error("bot inconnu : {0}")]
    UnknownBot(String),
    #[error("provider inconnu : {0} (à déclarer dans la config globale)")]
    UnknownProvider(String),
    #[error("persona introuvable : {0}")]
    UnknownPersona(String),
    #[error("variable d'environnement {0} absente ou vide")]
    MissingKey(String),
    #[error("provider {0} : `base_url` manquante")]
    MissingUrl(String),
    #[error("provider {0} : `api_key_env` manquant")]
    MissingKeyName(String),
    #[error("{0}")]
    Tool(String),
    #[error("existe déjà : {0}")]
    Exists(String),
    #[error("{0}")]
    Memory(String),
    #[error("salon inconnu : {0}")]
    UnknownRoom(String),
    #[error("salon invalide : {0}")]
    InvalidRoom(String),
    #[error("default_folder {0}")]
    DefaultFolder(String),
    #[error("policy : {0}")]
    Policy(String),
    #[error(transparent)]
    Provider(#[from] ProviderError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProviderKind {
    /// Toute API compatible `/chat/completions`.
    OpenAi,
    Anthropic,
    Gemini,
    Mock,
}

/// Source des mises à jour ; lue dans la seule config globale.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateConfig {
    pub url: String,
    /// Clé publique minisign.
    pub public_key: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderConfig {
    pub kind: ProviderKind,
    #[serde(default)]
    pub base_url: Option<String>,
    #[serde(default)]
    pub api_key_env: Option<String>,
    /// Nom d'un en-tête portant l'identifiant de conversation (type `openai`).
    #[serde(default)]
    pub session_header: Option<String>,
    /// Plafond optionnel, partagé par tous les bots de ce provider.
    #[serde(default)]
    pub requests_per_minute: Option<u32>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct GlobalFile {
    #[serde(default)]
    providers: BTreeMap<String, ProviderConfig>,
    #[serde(default)]
    update: Option<UpdateConfig>,
    #[serde(default)]
    default_folder: Option<PathBuf>,
    #[serde(default)]
    lang: Option<String>,
}

#[derive(Debug, Default)]
pub struct Config {
    pub providers: BTreeMap<String, ProviderConfig>,
    pub bots: BTreeMap<String, BotSpec>,
    pub update: Option<UpdateConfig>,
    /// Language of the text shown to people; global config only.
    pub lang: Option<String>,
    default_folder: Option<PathBuf>,
    /// Par ordre de priorité croissante.
    roots: Vec<PathBuf>,
}

/// Qui parle après un message dans un salon.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RoomMode {
    /// Seuls les bots @mentionnés.
    Mention,
    /// Chacun son tour, jusqu'à ce que tous passent.
    RoundRobin,
    /// Chacun réagit aux nouveaux messages, ou passe.
    #[default]
    Free,
    /// Un bot chef distribue la parole.
    Orchestrated,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RoomSpec {
    pub bots: Vec<String>,
    #[serde(default)]
    pub mode: RoomMode,
    /// Chef d'un salon `orchestrated`.
    #[serde(default)]
    pub lead: Option<String>,
}

/// Écrit un fichier qui ne doit pas déjà exister.
fn create(path: &Path, content: &str) -> Result<(), ConfigError> {
    let io = |source: std::io::Error| match source.kind() {
        std::io::ErrorKind::AlreadyExists => ConfigError::Exists(path.display().to_string()),
        _ => ConfigError::Io {
            path: path.to_owned(),
            source,
        },
    };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(io)?;
    }
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(io)?;
    std::io::Write::write_all(&mut file, content.as_bytes()).map_err(io)
}

/// Dossier global : `$VELOCE_HOME`, sinon `~/.veloce`.
pub fn global_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("VELOCE_HOME") {
        return Some(dir.into());
    }
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(|home| PathBuf::from(home).join(".veloce"))
}

/// Premier `.veloce/` trouvé en remontant depuis `start`. Ni le dossier global
/// ni celui de `$HOME` (distinct quand `VELOCE_HOME` est défini) n'est un projet.
pub fn project_dir(start: &Path, global: &Path) -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".veloce"));
    start
        .ancestors()
        .map(|d| d.join(".veloce"))
        .find(|d| d.is_dir() && d != global && Some(d) != home.as_ref())
}

fn valid_name(name: &str) -> Result<(), ConfigError> {
    let ok = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    ok.then_some(())
        .ok_or_else(|| ConfigError::InvalidName(name.to_owned()))
}

/// `Ok(None)` si le fichier n'existe pas.
fn read(path: &Path) -> Result<Option<String>, ConfigError> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(ConfigError::Io {
            path: path.to_owned(),
            source,
        }),
    }
}

fn parse<T: serde::de::DeserializeOwned>(path: &Path, text: &str) -> Result<T, ConfigError> {
    toml::from_str(text).map_err(|source| ConfigError::Parse {
        path: path.to_owned(),
        source: Box::new(source),
    })
}

impl Config {
    pub fn load(global: &Path, project: Option<&Path>) -> Result<Self, ConfigError> {
        let mut config = Config::default();

        let file = global.join("config.toml");
        if let Some(text) = read(&file)? {
            let parsed: GlobalFile = parse(&file, &text)?;
            config.providers = parsed.providers;
                config.lang = parsed.lang;
            config.update = parsed.update;
            config.default_folder = parsed.default_folder;
        }

        config.roots = std::iter::once(global)
            .chain(project)
            .map(Path::to_owned)
            .collect();
        for root in &config.roots {
            let dir = root.join("bots");
            let entries = match std::fs::read_dir(&dir) {
                Ok(entries) => entries,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(source) => return Err(ConfigError::Io { path: dir, source }),
            };
            for entry in entries {
                let path = entry
                    .map_err(|source| ConfigError::Io {
                        path: dir.clone(),
                        source,
                    })?
                    .path();
                if path.extension().is_none_or(|e| e != "toml") {
                    continue;
                }
                let Some(text) = read(&path)? else { continue };
                let mut bot: BotSpec = parse(&path, &text)?;
                // Un dépôt cloné ne peut pas lever les garde-fous.
                if root != global && bot.policy > Profile::Auto {
                    bot.policy = Profile::Auto;
                }
                valid_name(&bot.name)?;
                config.bots.insert(bot.name.clone(), bot);
            }
        }
        Ok(config)
    }

    /// Écrit un nouveau bot et sa persona dans `root`, sans rien écraser.
    pub fn create_bot(&self, root: &Path, bot: &BotSpec, persona: &str) -> Result<(), ConfigError> {
        valid_name(&bot.name)?;
        if self.bots.contains_key(&bot.name) {
            return Err(ConfigError::Exists(bot.name.clone()));
        }
        let text = toml::to_string(bot).map_err(|e| ConfigError::Tool(e.to_string()))?;
        create(
            &root.join("personas").join(format!("{}.md", bot.name)),
            persona,
        )?;
        create(&root.join("bots").join(format!("{}.toml", bot.name)), &text)
    }

    /// Fichier qui définit ce bot, celui du projet d'abord.
    pub fn bot_file(&self, name: &str) -> Result<PathBuf, ConfigError> {
        valid_name(name)?;
        self.roots
            .iter()
            .rev()
            .map(|r| r.join("bots").join(format!("{name}.toml")))
            .find(|p| p.is_file())
            .ok_or_else(|| ConfigError::UnknownBot(name.to_owned()))
    }

    /// Une persona du nom du bot qu'aucun autre n'utilise.
    fn owns_persona(&self, name: &str) -> bool {
        !self
            .bots
            .values()
            .any(|b| b.name != name && b.persona.as_deref() == Some(name))
    }

    /// Réécrit la définition d'un bot existant, et sa persona si elle est donnée.
    pub fn update_bot(&self, bot: &BotSpec, persona: Option<&str>) -> Result<(), ConfigError> {
        let file = self.bot_file(&bot.name)?;
        let mut bot = bot.clone();
        let write = |path: &Path, text: &str| {
            std::fs::write(path, text).map_err(|source| ConfigError::Io {
                path: path.to_owned(),
                source,
            })
        };
        if let Some(text) = persona {
            if !self.owns_persona(&bot.name) {
                return Err(ConfigError::Exists(format!("persona {}", bot.name)));
            }
            bot.persona = Some(bot.name.clone());
            let root = file.parent().and_then(Path::parent).unwrap_or(&file);
            let dir = root.join("personas");
            std::fs::create_dir_all(&dir).map_err(|source| ConfigError::Io {
                path: dir.clone(),
                source,
            })?;
            write(&dir.join(format!("{}.md", bot.name)), text)?;
        }
        let text = toml::to_string(&bot).map_err(|e| ConfigError::Tool(e.to_string()))?;
        write(&file, &text)
    }

    /// Supprime la définition d'un bot, et sa persona si elle n'est qu'à lui.
    pub fn remove_bot(&self, name: &str) -> Result<(), ConfigError> {
        valid_name(name)?;
        let persona = self.owns_persona(name);
        for root in &self.roots {
            let mut files = vec![root.join("bots").join(format!("{name}.toml"))];
            if persona {
                files.push(root.join("personas").join(format!("{name}.md")));
            }
            for path in files {
                match std::fs::remove_file(&path) {
                    Err(source) if source.kind() != std::io::ErrorKind::NotFound => {
                        return Err(ConfigError::Io { path, source });
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }

    pub fn room(&self, name: &str) -> Result<RoomSpec, ConfigError> {
        valid_name(name)?;
        for root in self.roots.iter().rev() {
            let path = root.join("rooms").join(format!("{name}.toml"));
            if let Some(text) = read(&path)? {
                let room: RoomSpec = parse(&path, &text)?;
                self.check_room(&room)?;
                return Ok(room);
            }
        }
        Err(ConfigError::UnknownRoom(name.to_owned()))
    }

    pub fn create_room(&self, root: &Path, name: &str, room: &RoomSpec) -> Result<(), ConfigError> {
        valid_name(name)?;
        self.check_room(room)?;
        let text = toml::to_string(room).map_err(|e| ConfigError::Tool(e.to_string()))?;
        create(&root.join("rooms").join(format!("{name}.toml")), &text)
    }

    fn check_room(&self, room: &RoomSpec) -> Result<(), ConfigError> {
        let invalid = |why: &str| Err(ConfigError::InvalidRoom(why.into()));
        if room.bots.is_empty() {
            return invalid("aucun bot");
        }
        for (i, bot) in room.bots.iter().enumerate() {
            self.bot(bot)?;
            if room.bots[..i].contains(bot) {
                return invalid("bot en double");
            }
        }
        match &room.lead {
            Some(lead) if !room.bots.contains(lead) => invalid("le chef doit être membre"),
            None if room.mode == RoomMode::Orchestrated => invalid("`orchestrated` exige un chef"),
            _ => Ok(()),
        }
    }

    pub fn bot(&self, name: &str) -> Result<&BotSpec, ConfigError> {
        self.bots
            .get(name)
            .ok_or_else(|| ConfigError::UnknownBot(name.to_owned()))
    }

    pub fn persona(&self, bot: &BotSpec) -> Result<String, ConfigError> {
        let Some(name) = &bot.persona else {
            return Ok(String::new());
        };
        valid_name(name)?;
        for root in self.roots.iter().rev() {
            if let Some(text) = read(&root.join("personas").join(format!("{name}.md")))? {
                return Ok(text.trim().to_owned());
            }
        }
        Err(ConfigError::UnknownPersona(name.clone()))
    }

    /// Dossier de travail des conversations qui n'en ont pas : `default_folder`
    /// de la config globale, sinon `~/veloce-work`. Créé au besoin.
    pub fn default_folder(&self) -> Result<PathBuf, ConfigError> {
        let home = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from);
        let wanted = match &self.default_folder {
            Some(path) => match (path.strip_prefix("~"), &home) {
                (Ok(rest), Some(home)) => home.join(rest),
                _ => path.clone(),
            },
            None => home
                .as_ref()
                .ok_or_else(|| ConfigError::DefaultFolder("HOME introuvable".into()))?
                .join("veloce-work"),
        };
        let fail = |why: &str| ConfigError::DefaultFolder(format!("{} : {why}", wanted.display()));
        if !wanted.is_absolute() {
            return Err(fail("chemin absolu attendu"));
        }
        std::fs::create_dir_all(&wanted).map_err(|e| fail(&e.to_string()))?;
        let folder = wanted.canonicalize().map_err(|e| fail(&e.to_string()))?;
        let real = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_owned());
        // Tout le dossier personnel serait alors exposé aux commandes.
        if home.is_some_and(|h| real(&h).starts_with(&folder)) {
            return Err(fail("trop large, choisir un sous-dossier"));
        }
        if let Some(global) = self.roots.first()
            && folder.starts_with(real(global))
        {
            return Err(fail("dans le dossier privé de Veloce"));
        }
        Ok(folder)
    }

    /// Policy d'un bot : `policy.toml` global, puis celui du projet, qui ne
    /// peut que restreindre.
    pub fn policy(&self, profile: Profile, workspace: PathBuf) -> Result<Policy, ConfigError> {
        let global = self.roots.first().cloned().unwrap_or_default();
        let mut policy = Policy::new(profile, workspace, global);
        for (i, root) in self.roots.iter().enumerate() {
            if let Some(text) = read(&root.join("policy.toml"))? {
                policy
                    .add_rules(&text, i == 0)
                    .map_err(ConfigError::Policy)?;
            }
        }
        Ok(policy)
    }

    pub fn provider(&self, name: &str) -> Result<Arc<dyn Provider>, ConfigError> {
        let config = self
            .providers
            .get(name)
            .ok_or_else(|| ConfigError::UnknownProvider(name.to_owned()))?;
        let key = match &config.api_key_env {
            Some(var) => Some(
                std::env::var(var)
                    .ok()
                    .filter(|k| !k.is_empty())
                    .ok_or_else(|| ConfigError::MissingKey(var.clone()))?,
            ),
            None => None,
        };
        let url = || {
            config
                .base_url
                .as_deref()
                .ok_or_else(|| ConfigError::MissingUrl(name.into()))
        };
        let limit = config.requests_per_minute;
        Ok(match config.kind {
            ProviderKind::OpenAi => {
                let mut provider = OpenAiCompat::new(url()?, key)?;
                if let Some(header) = &config.session_header {
                    provider = provider.with_session_header(header.clone());
                }
                Arc::new(provider.with_rate_limit(limit))
            }
            ProviderKind::Anthropic => Arc::new(
                Anthropic::new(
                    config
                        .base_url
                        .as_deref()
                        .unwrap_or("https://api.anthropic.com"),
                    key.ok_or_else(|| ConfigError::MissingKeyName(name.into()))?,
                )?
                .with_rate_limit(limit),
            ),
            ProviderKind::Gemini => Arc::new(
                Gemini::new(
                    config
                        .base_url
                        .as_deref()
                        .unwrap_or("https://generativelanguage.googleapis.com/v1beta"),
                    key.ok_or_else(|| ConfigError::MissingKeyName(name.into()))?,
                )?
                .with_rate_limit(limit),
            ),
            ProviderKind::Mock => Arc::new(MockProvider::default()),
        })
    }
}
