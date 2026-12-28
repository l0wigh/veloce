//! Configuration: global `~/.veloce/`, overridden by `<project>/.veloce/`.
//!
//! Security: providers are only read from the global config. Otherwise a
//! cloned repository could redirect an API key to its own server.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, RwLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use veloce_policy::Policy;
use veloce_proto::{BotSpec, Profile};
use veloce_providers::{
    Anthropic, CLAUDE_CODE_MODELS, ClaudeCode, Gemini, MISTRAL_VIBE_MODELS, MistralVibe,
    MockProvider, ModelApi, OpenAiCompat, OpencodeZen, Provider, ProviderError, QuotaCache,
    VibeError, list_claude_models, list_priced, list_vibe_models, vibe_home,
};

use crate::mcp_config::McpServer;
use crate::pricing::{self, Pricing};

const ANTHROPIC_URL: &str = "https://api.anthropic.com";
const GEMINI_URL: &str = "https://generativelanguage.googleapis.com/v1beta";

/// How long a fetched list of models is kept: opening the settings again does
/// not ask the provider each time.
const MODELS_TTL: Duration = Duration::from_secs(5 * 60);

/// Lists fetched from providers, by provider and its source, with when they
/// were fetched. Shared by the whole process.
type ModelsCache = BTreeMap<String, (Instant, Vec<String>)>;
static MODELS_CACHE: LazyLock<Mutex<ModelsCache>> = LazyLock::new(Mutex::default);

/// Held from the reading of a bot file to its writing: two changes at once would
/// lose one. Never taken twice by the same thread, nor across an `await`.
pub fn bot_files() -> std::sync::MutexGuard<'static, ()> {
    static BOT_FILES: Mutex<()> = Mutex::new(());
    BOT_FILES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Held while a program (`claude`, `vibe-acp`) is asked for its models.
static PROGRAM_LISTING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// The cached list and whether it is still fresh.
fn cached_models(key: &str) -> Option<(Vec<String>, bool)> {
    let cache = MODELS_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let (at, models) = cache.get(key)?;
    Some((models.clone(), at.elapsed() < MODELS_TTL))
}

fn cache_models(key: &str, models: &[String]) {
    let mut cache = MODELS_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    cache.insert(key.to_owned(), (Instant::now(), models.to_vec()));
}

fn constant(models: &[&str]) -> Vec<String> {
    models.iter().map(|m| (*m).to_owned()).collect()
}

/// Every tool a bot can be given.
pub const TOOLS: &[&str] = &[
    "read",
    "write",
    "edit",
    "glob",
    "grep",
    "shell",
    "http_fetch",
    "ask",
    "subagent",
    "memory",
    "skills",
    "web_search",
];

/// The tools there were when a bot file listed what it allowed: one that came
/// later is not refused by such a list. This list must never grow.
const LISTED: &[&str] = &[
    "read",
    "write",
    "edit",
    "glob",
    "grep",
    "shell",
    "http_fetch",
    "ask",
    "memory",
    "skills",
];

/// In a bot file, every tool but those written `-name`.
const ALL: &str = "all";

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("{}", veloce_i18n::t!("core.config.io", path = .path.display(), error = .source))]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{}", veloce_i18n::t!("core.config.parse", path = .path.display(), error = .source))]
    Parse {
        path: PathBuf,
        source: Box<toml::de::Error>,
    },
    #[error("{}", veloce_i18n::t!("core.config.invalid_name", name = .0))]
    InvalidName(String),
    #[error("{}", veloce_i18n::t!("core.config.cut_without_all", path = .path.display(), tool = .tool))]
    CutWithoutAll { path: PathBuf, tool: String },
    #[error("{}", veloce_i18n::t!("core.config.unknown_bot", name = .0))]
    UnknownBot(String),
    /// Its file does not read: why, naming the file.
    #[error("{0}")]
    BrokenBot(String),
    #[error("{}", veloce_i18n::t!("core.config.invalid_mcp", name = .name, reason = .reason))]
    InvalidMcp { name: String, reason: String },
    #[error("{}", veloce_i18n::t!("core.config.unknown_mcp", bot = .bot, server = .server))]
    UnknownMcp { bot: String, server: String },
    #[error("{}", veloce_i18n::t!("core.config.unknown_provider", name = .0))]
    UnknownProvider(String),
    #[error("{}", veloce_i18n::t!("core.config.unknown_persona", name = .0))]
    UnknownPersona(String),
    #[error("{}", veloce_i18n::t!("core.config.missing_key", name = .0))]
    MissingKey(String),
    #[error("{}", veloce_i18n::t!("core.config.missing_url", name = .0))]
    MissingUrl(String),
    #[error("{}", veloce_i18n::t!("core.config.missing_key_name", name = .0))]
    MissingKeyName(String),
    #[error("{0}")]
    Tool(String),
    #[error("{}", veloce_i18n::t!("core.config.exists", name = .0))]
    Exists(String),
    #[error("{0}")]
    Memory(String),
    #[error("{}", veloce_i18n::t!("core.config.conversation_busy", id = .0))]
    ConversationBusy(i64),
    #[error("{}", veloce_i18n::t!("core.config.room_busy", name = .0))]
    RoomBusy(String),
    #[error("{}", veloce_i18n::t!("core.config.unknown_room", name = .0))]
    UnknownRoom(String),
    #[error("{}", veloce_i18n::t!("core.config.invalid_room", reason = .0))]
    InvalidRoom(String),
    #[error("{}", veloce_i18n::t!("core.config.default_folder", reason = .0))]
    DefaultFolder(String),
    #[error("{}", veloce_i18n::t!("core.config.policy", error = .0))]
    Policy(String),
    #[error(transparent)]
    Provider(#[from] ProviderError),
}

/// Error of a store attach. The store reports a conversation held by another
/// process with `ALREADY_OPEN`: that case gets its own error, the rest stays `Memory`.
pub(crate) fn attach_error(error: String, busy: ConfigError) -> ConfigError {
    if error == veloce_memory::ALREADY_OPEN {
        busy
    } else {
        ConfigError::Memory(error)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProviderKind {
    /// Any `/chat/completions` compatible API.
    OpenAi,
    /// OpenCode Zen: `/chat/completions`, `/responses` or `/messages` by model.
    #[serde(rename = "opencode-zen")]
    OpencodeZen,
    Anthropic,
    Gemini,
    /// The installed `claude` program, signed in with a subscription.
    #[serde(rename = "claude-code")]
    ClaudeCode,
    /// The installed `vibe-acp` program (Mistral Vibe), signed in with a subscription.
    #[serde(rename = "mistral-vibe")]
    MistralVibe,
    Mock,
}

/// Source of updates; read from the global config only.
#[derive(Debug, Clone, Deserialize)]
pub struct UpdateConfig {
    pub url: String,
    /// Minisign public key.
    pub public_key: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ProviderConfig {
    pub kind: ProviderKind,
    #[serde(default)]
    pub base_url: Option<String>,
    #[serde(default)]
    pub api_key_env: Option<String>,
    /// Name of a header carrying the conversation identifier (`openai` and `opencode-zen`).
    #[serde(default)]
    pub session_header: Option<String>,
    /// Optional cap, shared by all the bots of this provider.
    #[serde(default)]
    pub requests_per_minute: Option<u32>,
    /// Program to run: `claude` by default (type `claude-code`), `vibe-acp`
    /// (type `mistral-vibe`).
    #[serde(default)]
    pub command: Option<String>,
}

/// `[shell]`: global config only.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ShellConfig {
    /// Longest `timeout` a command may be given, in seconds.
    #[serde(default)]
    pub max_timeout: Option<std::num::NonZeroU64>,
}

/// `[web]`: how browsers reach `veloce serve`; global config only.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct WebConfig {
    /// Address behind a reverse proxy, such as `https://veloce.example.org`.
    #[serde(default)]
    pub public_url: Option<String>,
    /// `false` turns off the sign-in to a Claude subscription from the
    /// interface (`signin.*`); `veloce login claude` still works.
    #[serde(default)]
    pub claude_sign_in: Option<bool>,
}

/// `[search]`: the engine of `web_search`; global config only.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct SearchConfig {
    /// `exa` (the default, DuckDuckGo if it fails), `duckduckgo` or `none`, which removes the tool.
    #[serde(default)]
    pub provider: Option<String>,
}

/// `[voice.input]` and `[voice.output]`; global config only.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct VoiceConfig {
    #[serde(default)]
    pub input: veloce_proto::VoiceSide,
    #[serde(default)]
    pub output: veloce_proto::VoiceSide,
}

/// `[prices."provider/model"]`, in dollars per million tokens. It replaces what
/// the provider publishes.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct Price {
    #[serde(deserialize_with = "amount")]
    pub input: f64,
    #[serde(deserialize_with = "amount")]
    pub output: f64,
    #[serde(default, deserialize_with = "optional_amount")]
    pub cache_read: Option<f64>,
    #[serde(default, deserialize_with = "optional_amount")]
    pub cache_write: Option<f64>,
}

fn amount<'de, D: serde::Deserializer<'de>>(from: D) -> Result<f64, D::Error> {
    // TOML writes `3` as an integer, which `f64` accepts.
    let value = f64::deserialize(from)?;
    (value.is_finite() && value >= 0.0)
        .then_some(value)
        .ok_or_else(|| serde::de::Error::custom("a price cannot be negative"))
}

fn optional_amount<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Option<f64>, D::Error> {
    amount(from).map(Some)
}

#[derive(Debug, Default, Deserialize)]
struct GlobalFile {
    #[serde(default)]
    prices: BTreeMap<String, Price>,
    #[serde(default)]
    providers: BTreeMap<String, ProviderConfig>,
    #[serde(default)]
    update: Option<UpdateConfig>,
    #[serde(default)]
    default_folder: Option<PathBuf>,
    #[serde(default)]
    lang: Option<String>,
    #[serde(default)]
    web: WebConfig,
    #[serde(default)]
    shell: ShellConfig,
    #[serde(default)]
    search: SearchConfig,
    #[serde(default)]
    voice: VoiceConfig,
    #[serde(default)]
    mcp: BTreeMap<String, McpServer>,
}

#[derive(Debug, Default)]
pub struct Config {
    /// Last subscription quotas reported by the providers built from this config.
    /// Absent outside a `Team`; never serialized or read from a file.
    pub(crate) quotas: Option<QuotaCache>,
    /// What `config.toml` holds that Veloce does not know (an unknown field is
    /// ignored), as sentences for the person: shown by `serve` and `doctor`.
    pub warnings: Vec<String>,
    pub providers: BTreeMap<String, ProviderConfig>,
    pub bots: BTreeMap<String, BotSpec>,
    /// The bots left out because their file does not read, by the name of the
    /// file, and why. They still exist: nothing may take them for deleted.
    pub broken: BTreeMap<String, String>,
    /// By `provider/model`; global config only.
    pub prices: BTreeMap<String, Price>,
    pub update: Option<UpdateConfig>,
    /// Language of the text shown to people; global config only.
    pub lang: Option<String>,
    /// Global config only.
    pub web: WebConfig,
    /// `[shell] max_timeout`, in seconds; global config only.
    pub shell_max_timeout: Option<u64>,
    /// `[search]`; global config only.
    pub search: SearchConfig,
    /// `[voice]`; global config only.
    pub voice: VoiceConfig,
    /// `[mcp.<name>]`; global config only.
    pub mcp: BTreeMap<String, McpServer>,
    default_folder: Option<PathBuf>,
    /// By increasing order of priority.
    roots: Vec<PathBuf>,
}

/// Who speaks after a message in a room.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RoomMode {
    /// Only the @mentioned bots.
    Mention,
    /// Each in turn, until all of them pass.
    RoundRobin,
    /// Each reacts to new messages, or passes.
    #[default]
    Free,
    /// A lead bot hands out the floor.
    Orchestrated,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RoomSpec {
    pub bots: Vec<String>,
    #[serde(default)]
    pub mode: RoomMode,
    /// Lead of an `orchestrated` room.
    #[serde(default)]
    pub lead: Option<String>,
}

/// Writes a file that must not already exist.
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

/// Replaces the content of a file at once: a reader sees the old one or the new
/// one, and a write that fails leaves the old one. A link is followed, the
/// rights of the file are kept, and a read-only file is refused.
fn replace(path: &Path, content: &str) -> std::io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    // Opened first, and not cut: a file that refuses to be written stays.
    let rights = match std::fs::OpenOptions::new().write(true).open(path) {
        Ok(file) => file.metadata()?.permissions(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return std::fs::write(path, content);
        }
        Err(e) => return Err(e),
    };
    let path = path.canonicalize()?;
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    // Not a `.toml`: a load of the bots does not read it.
    let mut temporary = path.clone().into_os_string();
    temporary.push(format!(".{}-{number}", std::process::id()));
    let temporary = PathBuf::from(temporary);
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .and_then(|mut file| {
            file.set_permissions(rights)?;
            std::io::Write::write_all(&mut file, content.as_bytes())?;
            file.sync_all()?;
            std::fs::rename(&temporary, &path)
        });
    if written.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    written
}

/// Global folder: `$VELOCE_HOME`, else `~/.veloce`.
pub fn global_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("VELOCE_HOME") {
        return Some(dir.into());
    }
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(|home| PathBuf::from(home).join(".veloce"))
}

/// First `.veloce/` found going up from `start`. Neither the global folder
/// nor the one of `$HOME` (distinct when `VELOCE_HOME` is set) is a project.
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

/// `Ok(None)` if the file does not exist.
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

/// Keys saved while running. The environment cannot be changed safely once
/// other threads exist, so they are kept here and win over it.
static SECRETS: RwLock<BTreeMap<String, String>> = RwLock::new(BTreeMap::new());
static SECRETS_REVISION: AtomicU64 = AtomicU64::new(0);

/// Makes a key usable at once by this process.
pub fn set_secret(var: &str, value: &str) {
    let mut secrets = SECRETS.write().unwrap_or_else(|e| e.into_inner());
    secrets.insert(var.to_owned(), value.to_owned());
    SECRETS_REVISION.fetch_add(1, Ordering::SeqCst);
}

/// Value of the key variable `var`, if it is not empty.
pub fn secret(var: &str) -> Option<String> {
    let secrets = SECRETS.read().unwrap_or_else(|e| e.into_inner());
    secrets
        .get(var)
        .cloned()
        .or_else(|| std::env::var(var).ok())
        .filter(|v| !v.is_empty())
}

/// Changes when a key does: providers built before are then out of date.
pub(crate) fn secrets_revision() -> u64 {
    SECRETS_REVISION.load(Ordering::SeqCst)
}

/// Providers every bot can use without declaring anything.
pub fn built_in_providers() -> BTreeMap<String, ProviderConfig> {
    use ProviderKind::{Anthropic, ClaudeCode, Gemini, MistralVibe, OpenAi, OpencodeZen};
    [
        (
            "anthropic",
            Anthropic,
            None,
            Some("ANTHROPIC_API_KEY"),
            None,
        ),
        ("claude-code", ClaudeCode, None, None, None),
        ("mistral-vibe", MistralVibe, None, None, None),
        ("gemini", Gemini, None, Some("GEMINI_API_KEY"), None),
        (
            "mistral",
            OpenAi,
            Some("https://api.mistral.ai/v1"),
            Some("MISTRAL_API_KEY"),
            None,
        ),
        (
            "ollama",
            OpenAi,
            Some("http://localhost:11434/v1"),
            None,
            None,
        ),
        (
            "openai",
            OpenAi,
            Some("https://api.openai.com/v1"),
            Some("OPENAI_API_KEY"),
            None,
        ),
        (
            "opencode",
            OpencodeZen,
            Some("https://opencode.ai/inference/v1"),
            Some("OPENCODE_API_KEY"),
            Some("x-opencode-session"),
        ),
        (
            "opencode-go",
            OpenAi,
            Some("https://opencode.ai/zen/go/v1"),
            Some("OPENCODE_API_KEY"),
            Some("x-opencode-session"),
        ),
        (
            "openrouter",
            OpenAi,
            Some("https://openrouter.ai/api/v1"),
            Some("OPENROUTER_API_KEY"),
            None,
        ),
    ]
    .into_iter()
    .map(|(name, kind, url, key, session)| {
        let provider = ProviderConfig {
            kind,
            base_url: url.map(str::to_owned),
            api_key_env: key.map(str::to_owned),
            session_header: session.map(str::to_owned),
            requests_per_minute: None,
            command: None,
        };
        (name.to_owned(), provider)
    })
    .collect()
}

/// Release source compiled in by `scripts/release.sh`, if any.
fn built_in_update() -> Option<UpdateConfig> {
    Some(UpdateConfig {
        url: option_env!("VELOCE_UPDATE_URL")?.to_owned(),
        public_key: option_env!("VELOCE_UPDATE_PUBKEY")?.to_owned(),
    })
}

fn parse<T: serde::de::DeserializeOwned>(path: &Path, text: &str) -> Result<T, ConfigError> {
    toml::from_str(text).map_err(|source| ConfigError::Parse {
        path: path.to_owned(),
        source: Box::new(source),
    })
}

/// Reads the global `config.toml`. A field Veloce does not know is not an
/// error: it is returned, as a warning naming the field and its section.
fn parse_global(path: &Path, text: &str) -> Result<(GlobalFile, Vec<String>), ConfigError> {
    let fail = |source| ConfigError::Parse {
        path: path.to_owned(),
        source: Box::new(source),
    };
    let de = toml::Deserializer::parse(text).map_err(fail)?;
    let mut warnings = Vec::new();
    let file = serde_ignored::deserialize(de, |ignored| warnings.push(unknown_field(&ignored)))
        .map_err(fail)?;
    Ok((file, warnings))
}

/// `unknown field "foo" in [server]` for the path of an ignored key.
fn unknown_field(path: &serde_ignored::Path) -> String {
    use serde_ignored::Path;
    let mut keys = Vec::new();
    let mut at = path;
    loop {
        match at {
            Path::Root => break,
            Path::Map { parent, key } => {
                keys.push(key.clone());
                at = parent;
            }
            Path::Seq { parent, index } => {
                keys.push(index.to_string());
                at = parent;
            }
            Path::Some { parent }
            | Path::NewtypeStruct { parent }
            | Path::NewtypeVariant { parent } => at = parent,
        }
    }
    keys.reverse();
    let field = keys.pop().unwrap_or_default();
    if keys.is_empty() {
        return veloce_i18n::t!("core.config.unknown_field_root", field = field);
    }
    veloce_i18n::t!(
        "core.config.unknown_field",
        field = field,
        section = keys.join(".")
    )
}

/// The tools a bot has, among `known`, from the `tools` of its file. The error
/// is a `-name` written without `all`.
fn tools_from_file(written: &[String], known: &[&str]) -> Result<Vec<String>, String> {
    let has = |tool: &str| written.iter().any(|w| w == tool);
    if has(ALL) {
        let cut = |tool: &str| written.iter().any(|w| w.strip_prefix('-') == Some(tool));
        let kept = known.iter().filter(|tool| !cut(tool));
        return Ok(kept.map(|tool| (*tool).to_owned()).collect());
    }
    if let Some(cut) = written.iter().find(|w| w.starts_with('-')) {
        return Err(cut.clone());
    }
    let mut tools = written.to_vec();
    // No tool at all stays so, whatever comes later.
    if !tools.is_empty() {
        let later = known.iter().filter(|t| !LISTED.contains(t) && !has(t));
        tools.extend(later.map(|tool| (*tool).to_owned()));
    }
    Ok(tools)
}

/// The `tools` to write for a bot that has these: what is cut is what is kept
/// in the file, so that a tool added later is on.
fn tools_for_file(tools: &[String], known: &[&str]) -> Vec<String> {
    if tools.is_empty() {
        return Vec::new();
    }
    let cut = known
        .iter()
        .filter(|&&tool| !tools.iter().any(|t| t == tool))
        .map(|tool| format!("-{tool}"));
    std::iter::once(ALL.to_owned()).chain(cut).collect()
}

/// The only way to read a bot file.
pub(crate) fn parse_bot(path: &Path, text: &str) -> Result<BotSpec, ConfigError> {
    let mut bot: BotSpec = parse(path, text)?;
    bot.tools = tools_from_file(&bot.tools, TOOLS).map_err(|tool| ConfigError::CutWithoutAll {
        path: path.to_owned(),
        tool,
    })?;
    Ok(bot)
}

/// Reads a bot file for `Config::load`: a `[[cron]]` table that does not read
/// (unknown key, missing field, bad value) is left out alone, with a warning,
/// instead of leaving out the bot. Any other fault of the file leaves out this
/// bot alone (`Config::broken`). `stored_bot` stays strict: a change is refused while the
/// file is wrong, so that rewriting it never drops a table.
fn load_bot(path: &Path, text: &str) -> Result<(BotSpec, Vec<String>), ConfigError> {
    let error = match parse_bot(path, text) {
        Ok(bot) => return Ok((bot, Vec::new())),
        Err(error) => error,
    };
    let Ok(mut table) = toml::from_str::<toml::Table>(text) else {
        return Err(error);
    };
    let Some(cron) = table.remove("cron") else {
        return Err(error);
    };
    // Without its jobs the file must read as it is: else the fault is elsewhere.
    let Ok(rest) = toml::to_string(&table) else {
        return Err(error);
    };
    let Ok(mut bot) = parse_bot(path, &rest) else {
        return Err(error);
    };
    let file = path.display();
    let mut warnings = Vec::new();
    match cron {
        toml::Value::Array(tables) => {
            for (index, table) in tables.into_iter().enumerate() {
                let name = table
                    .get("name")
                    .and_then(toml::Value::as_str)
                    .map_or_else(|| format!("#{}", index + 1), |name| format!("`{name}`"));
                match table.try_into::<veloce_proto::CronSpec>() {
                    Ok(spec) => bot.cron.push(spec),
                    Err(e) => warnings.push(format!(
                        "{file}: cron job {name} ignored: {}",
                        e.to_string().trim()
                    )),
                }
            }
        }
        _ => warnings.push(format!(
            "{file}: `cron` ignored: it must be a list of [[cron]] tables"
        )),
    }
    Ok((bot, warnings))
}

/// The only way to write a bot file.
pub fn bot_text(bot: &BotSpec) -> Result<String, ConfigError> {
    let mut bot = bot.clone();
    bot.tools = tools_for_file(&bot.tools, TOOLS);
    toml::to_string(&bot).map_err(|e| ConfigError::Tool(e.to_string()))
}

/// Checks the text of a global `config.toml` as `Config::load` would, without
/// reading anything else: what a write must pass before it replaces the file.
pub fn check_global_text(path: &Path, text: &str) -> Result<(), ConfigError> {
    let parsed: GlobalFile = parse(path, text)?;
    for (name, server) in &parsed.mcp {
        server
            .check(name)
            .map_err(|reason| ConfigError::InvalidMcp {
                name: name.clone(),
                reason,
            })?;
    }
    Ok(())
}

impl Config {
    /// The engine of `web_search`: `none` leaves the tool out.
    pub fn search_provider(&self) -> &str {
        self.search
            .provider
            .as_deref()
            .unwrap_or(veloce_tools::SEARCH_DEFAULT)
    }

    pub fn load(global: &Path, project: Option<&Path>) -> Result<Self, ConfigError> {
        let mut config = Config {
            providers: built_in_providers(),
            ..Config::default()
        };

        let file = global.join("config.toml");
        if let Some(text) = read(&file)? {
            let (parsed, warnings) = parse_global(&file, &text)?;
            config.warnings = warnings;
            // A declared provider replaces the built-in one of the same name.
            config.providers.extend(parsed.providers);
            config.prices = parsed.prices;
            config.lang = parsed.lang;
            config.web = parsed.web;
            config.shell_max_timeout = parsed.shell.max_timeout.map(Into::into);
            config.search = parsed.search;
            config.voice = parsed.voice;
            if let Err(error) = veloce_tools::check_search_provider(config.search_provider()) {
                config.warnings.push(format!("[search] provider: {error}"));
            }
            config.update = parsed.update;
            for (name, server) in &parsed.mcp {
                server
                    .check(name)
                    .map_err(|reason| ConfigError::InvalidMcp {
                        name: name.clone(),
                        reason,
                    })?;
            }
            config.mcp = parsed.mcp;
            config.default_folder = parsed.default_folder;
        }

        config.update = config.update.or_else(built_in_update);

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
            let mut broken = BTreeMap::new();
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
                let loaded = read(&path).and_then(|text| {
                    let Some(text) = text else { return Ok(None) };
                    let (bot, warnings) = load_bot(&path, &text)?;
                    valid_name(&bot.name)?;
                    Ok(Some((bot, warnings)))
                });
                // One file that does not read never stops the other bots.
                let (mut bot, warnings) = match loaded {
                    Ok(Some(loaded)) => loaded,
                    Ok(None) => continue,
                    Err(e) => {
                        let name = path.file_stem().unwrap_or_default().to_string_lossy();
                        let mut why = e.to_string().trim().to_owned();
                        let file = path.display().to_string();
                        if !why.contains(&file) {
                            why = format!("{file}: {why}");
                        }
                        broken.insert(name.into_owned(), why);
                        continue;
                    }
                };
                config.warnings.extend(warnings);
                // A cloned repository cannot lift the safeguards.
                if root != global && bot.policy > Profile::Auto {
                    bot.policy = Profile::Auto;
                }
                config.broken.remove(&bot.name);
                config.bots.insert(bot.name.clone(), bot);
            }
            // The bot of the same name in the global folder does not stand in
            // for one of the project: it may have other rights.
            for (name, why) in broken {
                config.bots.remove(&name);
                config.broken.insert(name, why);
            }
        }
        Ok(config)
    }

    /// Writes a new bot and its persona into `root`, without overwriting anything.
    pub fn create_bot(&self, root: &Path, bot: &BotSpec, persona: &str) -> Result<(), ConfigError> {
        valid_name(&bot.name)?;
        self.check_mcp(bot)?;
        self.readable(&bot.name)?;
        if self.bots.contains_key(&bot.name) {
            return Err(ConfigError::Exists(bot.name.clone()));
        }
        let text = bot_text(bot)?;
        create(
            &root.join("personas").join(format!("{}.md", bot.name)),
            persona,
        )?;
        create(&root.join("bots").join(format!("{}.toml", bot.name)), &text)
    }

    /// File that defines this bot, the project one first.
    pub fn bot_file(&self, name: &str) -> Result<PathBuf, ConfigError> {
        valid_name(name)?;
        self.roots
            .iter()
            .rev()
            .map(|r| r.join("bots").join(format!("{name}.toml")))
            .find(|p| p.is_file())
            .ok_or_else(|| ConfigError::UnknownBot(name.to_owned()))
    }

    /// The definition as written, without the limits applied on load: what a
    /// change must start from.
    pub fn stored_bot(&self, name: &str) -> Result<BotSpec, ConfigError> {
        let file = self.bot_file(name)?;
        let text = read(&file)?.ok_or_else(|| ConfigError::UnknownBot(name.to_owned()))?;
        parse_bot(&file, &text)
    }

    /// Models the provider offers. Fails when it cannot be reached or has no key.
    pub async fn models(&self, name: &str) -> Result<Vec<String>, ConfigError> {
        let config = self
            .providers
            .get(name)
            .ok_or_else(|| ConfigError::UnknownProvider(name.to_owned()))?;
        if config.kind == ProviderKind::Mock {
            return Ok(vec!["mock".into()]);
        }
        let key = format!(
            "{name}\u{1}{:?}\u{1}{}\u{1}{}",
            config.kind,
            config.base_url.as_deref().unwrap_or(""),
            config.command.as_deref().unwrap_or(""),
        );
        if let Some((models, true)) = cached_models(&key) {
            return Ok(models);
        }
        // A page asks for the same list from several places at once: one program
        // is started, the others find its answer in the cache.
        let _one = match config.kind {
            ProviderKind::ClaudeCode | ProviderKind::MistralVibe => {
                Some(PROGRAM_LISTING.lock().await)
            }
            _ => None,
        };
        if let Some((models, true)) = cached_models(&key) {
            return Ok(models);
        }
        let listed = match config.kind {
            ProviderKind::ClaudeCode => {
                let command = config.command.as_deref().unwrap_or("claude");
                let listed = match self.roots.first().map(|g| g.join("claude-code")) {
                    Some(root) => list_claude_models(command, &root).await.unwrap_or_default(),
                    None => Vec::new(),
                };
                if listed.is_empty() {
                    // Not cached: a program installed since is asked right away.
                    return Ok(constant(CLAUDE_CODE_MODELS));
                }
                Ok(listed)
            }
            ProviderKind::MistralVibe => {
                let command = config.command.as_deref().unwrap_or("vibe-acp");
                let home = vibe_home();
                // Without sign-in `vibe-acp` cannot announce anything: no program
                // is started for nothing (each view asks for the lists).
                let signed_in = std::fs::metadata(home.join("oidc_tokens.json"))
                    .is_ok_and(|m| m.is_file() && m.len() > 0);
                if !signed_in {
                    return Ok(constant(MISTRAL_VIBE_MODELS));
                }
                let listed = match self.roots.first().map(|g| g.join("mistral-vibe")) {
                    Some(root) => list_vibe_models(command, &home, &root).await,
                    None => Err(VibeError::Failed("no global home".into())),
                };
                match listed {
                    Ok(models) if !models.is_empty() => Ok(models),
                    // Not signed in, program missing, or nothing announced: the
                    // documented fallback list stands, and is not cached, so
                    // that a sign-in shows the real one right away.
                    _ => return Ok(constant(MISTRAL_VIBE_MODELS)),
                }
            }
            _ => self.fetch_models(name, config).await,
        };
        match listed {
            Ok(models) => {
                cache_models(&key, &models);
                Ok(models)
            }
            // A failure does not throw away the list we have.
            Err(error) => cached_models(&key).map(|(models, _)| models).ok_or(error),
        }
    }

    /// Asks the provider itself for its list (HTTP APIs), keeping the prices
    /// it publishes when it carries some.
    async fn fetch_models(
        &self,
        name: &str,
        config: &ProviderConfig,
    ) -> Result<Vec<String>, ConfigError> {
        let api = match config.kind {
            ProviderKind::OpenAi | ProviderKind::OpencodeZen => ModelApi::OpenAi,
            ProviderKind::Anthropic => ModelApi::Anthropic,
            ProviderKind::Gemini => ModelApi::Gemini,
            ProviderKind::ClaudeCode | ProviderKind::MistralVibe | ProviderKind::Mock => {
                return Err(ConfigError::UnknownProvider(name.to_owned()));
            }
        };
        let url = match (&config.base_url, config.kind) {
            (Some(url), _) => url.as_str(),
            (None, ProviderKind::Anthropic) => ANTHROPIC_URL,
            (None, ProviderKind::Gemini) => GEMINI_URL,
            (None, _) => return Err(ConfigError::MissingUrl(name.into())),
        };
        let key = match &config.api_key_env {
            Some(var) => Some(secret(var).ok_or_else(|| ConfigError::MissingKey(var.clone()))?),
            None => None,
        };
        let (models, costs) = list_priced(api, url, key.as_deref()).await?;
        // The list is at hand: keep the prices it carries.
        if let Some(global) = self.roots.first()
            && !costs.is_empty()
        {
            pricing::save(global, name, url, &costs);
        }
        Ok(models)
    }

    /// How to price the calls to a provider; None if they have no price.
    pub(crate) fn pricing(&self, name: &str, global: &Path) -> Option<Pricing> {
        let config = self.providers.get(name)?;
        // A subscription: nothing is billed by the token.
        if matches!(
            config.kind,
            ProviderKind::ClaudeCode | ProviderKind::MistralVibe
        ) {
            return None;
        }
        let prefix = format!("{name}/");
        let prices = self
            .prices
            .iter()
            .filter_map(|(key, price)| Some((key.strip_prefix(&prefix)?.to_owned(), *price)))
            .collect();
        let url = config.base_url.clone();
        let published = url.map(|url| {
            // Only OpenCode is known to publish prices: the others are not
            // asked in the background.
            let refresh =
                config.kind == ProviderKind::OpencodeZen || url.starts_with("https://opencode.ai/");
            pricing::Published::new(global, name, url, config.api_key_env.clone(), refresh)
        });
        Some(Pricing::new(prices, published))
    }

    /// Fails with the reason if the file of this bot does not read.
    pub fn readable(&self, name: &str) -> Result<(), ConfigError> {
        match self.broken.get(name) {
            Some(why) => Err(ConfigError::BrokenBot(why.clone())),
            None => Ok(()),
        }
    }

    /// A persona named after the bot that no other bot uses. A file that does
    /// not read may use it as soon as its text holds the name.
    fn owns_persona(&self, name: &str) -> bool {
        let maybe = |other: &String| {
            let text = self.bot_file(other).and_then(|file| read(&file));
            text.map_or(true, |text| text.is_some_and(|text| text.contains(name)))
        };
        if self
            .broken
            .keys()
            .any(|other| other != name && maybe(other))
        {
            return false;
        }
        !self
            .bots
            .values()
            .any(|b| b.name != name && b.persona.as_deref() == Some(name))
    }

    /// Rewrites the definition of an existing bot, and its persona if given.
    pub fn update_bot(&self, bot: &BotSpec, persona: Option<&str>) -> Result<(), ConfigError> {
        self.check_mcp(bot)?;
        let file = self.bot_file(&bot.name)?;
        let mut bot = bot.clone();
        let write = |path: &Path, text: &str| {
            replace(path, text).map_err(|source| ConfigError::Io {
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
        write(&file, &bot_text(&bot)?)
    }

    /// Deletes the definition of a bot, and its persona if it is its alone.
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
        let invalid = |why: String| Err(ConfigError::InvalidRoom(why));
        if room.bots.is_empty() {
            return invalid(veloce_i18n::t!("core.config.room_no_bot"));
        }
        for (i, bot) in room.bots.iter().enumerate() {
            self.bot(bot)?;
            if room.bots[..i].contains(bot) {
                return invalid(veloce_i18n::t!("core.config.room_duplicate_bot"));
            }
        }
        match &room.lead {
            Some(lead) if !room.bots.contains(lead) => {
                invalid(veloce_i18n::t!("core.config.room_lead_not_member"))
            }
            None if room.mode == RoomMode::Orchestrated => {
                invalid(veloce_i18n::t!("core.config.room_needs_lead"))
            }
            _ => Ok(()),
        }
    }

    /// A bot to use. A server it names that `[mcp]` does not declare is not an
    /// error here (it may have been deleted): see `Team::agent`; editing a bot
    /// still goes through `check_mcp`.
    pub fn bot(&self, name: &str) -> Result<&BotSpec, ConfigError> {
        self.readable(name)?;
        let bot = self
            .bots
            .get(name)
            .ok_or_else(|| ConfigError::UnknownBot(name.to_owned()))?;
        Ok(bot)
    }

    /// Fails on the first server of the bot that `[mcp]` does not declare.
    pub fn check_mcp(&self, bot: &BotSpec) -> Result<(), ConfigError> {
        match bot.mcp.iter().find(|s| !self.mcp.contains_key(*s)) {
            Some(server) => Err(ConfigError::UnknownMcp {
                bot: bot.name.clone(),
                server: server.clone(),
            }),
            None => Ok(()),
        }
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

    /// Working folder of the conversations that have none: `default_folder`
    /// from the global config, else `~/veloce-work`. Created if needed.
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
                .ok_or_else(|| ConfigError::DefaultFolder(veloce_i18n::t!("core.config.no_home")))?
                .join("veloce-work"),
        };
        let fail = |why: &str| {
            ConfigError::DefaultFolder(veloce_i18n::t!(
                "core.config.folder_error",
                path = wanted.display(),
                error = why
            ))
        };
        if !wanted.is_absolute() {
            return Err(fail(&veloce_i18n::t!("core.config.folder_not_absolute")));
        }
        std::fs::create_dir_all(&wanted).map_err(|e| fail(&e.to_string()))?;
        let folder = wanted.canonicalize().map_err(|e| fail(&e.to_string()))?;
        let real = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_owned());
        // The whole home directory would then be exposed to commands.
        if home.is_some_and(|h| real(&h).starts_with(&folder)) {
            return Err(fail(&veloce_i18n::t!("core.config.folder_too_broad")));
        }
        if let Some(global) = self.roots.first()
            && folder.starts_with(real(global))
        {
            return Err(fail(&veloce_i18n::t!("core.config.folder_private")));
        }
        Ok(folder)
    }

    /// Policy of a bot: global `policy.toml`, then the project one, which can
    /// only restrict.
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
            Some(var) => Some(secret(var).ok_or_else(|| ConfigError::MissingKey(var.clone()))?),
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
            ProviderKind::OpencodeZen => {
                let key = key.ok_or_else(|| ConfigError::MissingKeyName(name.into()))?;
                let mut provider = OpencodeZen::new(url()?, key)?;
                if let Some(header) = &config.session_header {
                    provider = provider.with_session_header(header.clone());
                }
                Arc::new(provider.with_rate_limit(limit))
            }
            ProviderKind::Anthropic => Arc::new(
                Anthropic::new(
                    config.base_url.as_deref().unwrap_or(ANTHROPIC_URL),
                    key.ok_or_else(|| ConfigError::MissingKeyName(name.into()))?,
                )?
                .with_rate_limit(limit),
            ),
            ProviderKind::Gemini => Arc::new(
                Gemini::new(
                    config.base_url.as_deref().unwrap_or(GEMINI_URL),
                    key.ok_or_else(|| ConfigError::MissingKeyName(name.into()))?,
                )?
                .with_rate_limit(limit),
            ),
            ProviderKind::ClaudeCode => {
                let provider = ClaudeCode::new(
                    config.command.as_deref().unwrap_or("claude"),
                    self.roots
                        .first()
                        .map(|global| global.join("claude-code"))
                        .ok_or_else(|| ConfigError::UnknownProvider(name.into()))?,
                );
                match &self.quotas {
                    Some(cache) => Arc::new(provider.with_quotas(cache.clone(), name)),
                    None => Arc::new(provider),
                }
            }
            ProviderKind::MistralVibe => Arc::new(MistralVibe::new(
                config.command.as_deref().unwrap_or("vibe-acp"),
                self.roots
                    .first()
                    .map(|global| global.join("mistral-vibe"))
                    .ok_or_else(|| ConfigError::UnknownProvider(name.into()))?,
            )),
            ProviderKind::Mock => Arc::new(MockProvider::default()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mistral_is_built_in_with_its_api_key() {
        let provider = &built_in_providers()["mistral"];
        assert_eq!(provider.kind, ProviderKind::OpenAi);
        assert_eq!(
            provider.base_url.as_deref(),
            Some("https://api.mistral.ai/v1")
        );
        assert_eq!(provider.api_key_env.as_deref(), Some("MISTRAL_API_KEY"));
    }

    #[test]
    fn mistral_vibe_is_built_in_as_a_subscription() {
        let providers = built_in_providers();
        let provider = &providers["mistral-vibe"];
        assert_eq!(provider.kind, ProviderKind::MistralVibe);
        assert!(provider.base_url.is_none() && provider.api_key_env.is_none());
        // The API of Mistral stays a separate provider, with its key.
        assert_eq!(providers["mistral"].kind, ProviderKind::OpenAi);
        let parsed: ProviderConfig = toml::from_str("kind = \"mistral-vibe\"").unwrap();
        assert_eq!(parsed.kind, ProviderKind::MistralVibe);
    }

    #[test]
    fn opencode_providers_are_built_in() {
        let providers = built_in_providers();
        for (name, kind, url) in [
            (
                "opencode",
                ProviderKind::OpencodeZen,
                "https://opencode.ai/inference/v1",
            ),
            (
                "opencode-go",
                ProviderKind::OpenAi,
                "https://opencode.ai/zen/go/v1",
            ),
        ] {
            let provider = &providers[name];
            assert_eq!(provider.kind, kind);
            assert_eq!(provider.base_url.as_deref(), Some(url));
            assert_eq!(provider.api_key_env.as_deref(), Some("OPENCODE_API_KEY"));
            assert_eq!(
                provider.session_header.as_deref(),
                Some("x-opencode-session")
            );
        }
        for (name, provider) in &providers {
            if !name.starts_with("opencode") {
                assert_eq!(provider.session_header, None, "{name}");
            }
        }
    }

    #[test]
    fn an_appearance_survives_a_bot_file() {
        use veloce_proto::Appearance;
        let path = Path::new("bots/a.toml");
        let plain = "name = \"a\"\nprovider = \"p\"\nmodel = \"m\"\n";
        let mut bot = parse_bot(path, plain).unwrap();
        assert!(bot.appearance.is_none());
        assert!(!bot_text(&bot).unwrap().contains("appearance"));
        let mut grid = vec!["............".to_owned(); 12];
        grid[5] = ".11.2..3.11.".into();
        let look = Appearance {
            body: "#10B981".into(),
            accent: "#F59E0B".into(),
            eyes: "#FFFFFF".into(),
            grid,
        };
        bot.appearance = Some(look.clone());
        bot.reasoning = None;
        assert!(!bot_text(&bot).unwrap().contains("role"));
        bot.role = Some("Lead Dev".into());
        let text = bot_text(&bot).unwrap();
        assert!(text.contains("role = \"Lead Dev\""), "{text}");
        let back = parse_bot(path, &text).unwrap();
        assert_eq!(back.appearance, Some(look));
        assert_eq!(back, bot);
    }

    #[test]
    fn a_voice_is_written_before_the_tables_of_a_bot_file() {
        let path = Path::new("bots/a.toml");
        let plain = "name = \"a\"\nprovider = \"p\"\nmodel = \"m\"\n";
        let mut bot = parse_bot(path, plain).unwrap();
        assert!(!bot_text(&bot).unwrap().contains("voice"));
        // Any name is read: an unknown one is ignored when speaking.
        bot.voice = Some("nobody".into());
        bot.appearance = Some(veloce_proto::Appearance {
            body: "#000000".into(),
            accent: "#000000".into(),
            eyes: "#000000".into(),
            grid: vec!["............".into(); 12],
        });
        let text = bot_text(&bot).unwrap();
        assert!(text.find("voice =") < text.find("[appearance]"), "{text}");
        assert_eq!(parse_bot(path, &text).unwrap(), bot);
    }

    fn names(tools: &[&str]) -> Vec<String> {
        tools.iter().map(|t| (*t).to_owned()).collect()
    }

    fn from_file(written: &[&str], known: &[&str]) -> Result<Vec<String>, String> {
        tools_from_file(&names(written), known)
    }

    #[test]
    fn an_empty_tool_list_stays_empty() {
        assert_eq!(from_file(&[], TOOLS), Ok(vec![]));
        assert_eq!(from_file(&[], &["read", "later"]), Ok(vec![]));
        assert!(tools_for_file(&[], TOOLS).is_empty());
    }

    #[test]
    fn all_gives_every_known_tool_but_the_cut_ones() {
        assert_eq!(from_file(&["all"], TOOLS), Ok(names(TOOLS)));
        let known = ["read", "shell", "ask"];
        let had = from_file(&["all", "-shell", "-gone"], &known);
        assert_eq!(had, Ok(names(&["read", "ask"])));
        // A cut wins over the same tool named.
        let had = from_file(&["shell", "all", "-shell"], &known);
        assert_eq!(had, Ok(names(&["read", "ask"])));
    }

    #[test]
    fn an_old_list_gets_the_tools_that_came_after_it() {
        let had = from_file(&["read", "typo"], TOOLS);
        assert_eq!(had, Ok(names(&["read", "typo", "subagent", "web_search"])));
        let had = from_file(&["subagent"], TOOLS);
        assert_eq!(had, Ok(names(&["subagent", "web_search"])));
        // Not being in an old list refuses none of the later ones.
        let had = from_file(&["shell"], &["shell", "read", "later"]);
        assert_eq!(had, Ok(names(&["shell", "later"])));
    }

    #[test]
    fn a_cut_without_all_is_refused() {
        assert_eq!(
            from_file(&["read", "-shell"], TOOLS),
            Err("-shell".to_owned())
        );
        let path = Path::new("bots/a.toml");
        let text = "name='a'\nprovider='p'\nmodel='m'\ntools=['-shell']\n";
        let error = parse_bot(path, text).unwrap_err().to_string();
        assert!(
            error.contains("bots/a.toml") && error.contains("-shell"),
            "{error}"
        );
    }

    #[test]
    fn a_written_list_reads_back_and_a_cut_tool_never_returns() {
        for tools in [&["read"][..], &["read", "ask", "skills"], TOOLS] {
            let written = tools_for_file(&names(tools), TOOLS);
            assert_eq!(written[0], "all");
            assert_eq!(tools_from_file(&written, TOOLS), Ok(names(tools)));
        }
        let written = tools_for_file(&names(&["ask", "read"]), &["read", "shell", "ask", "glob"]);
        assert_eq!(written, ["all", "-shell", "-glob"]);
        // A later Veloce knows one more tool.
        let known = ["read", "shell", "ask", "glob", "later"];
        let had = tools_from_file(&written, &known);
        assert_eq!(had, Ok(names(&["read", "ask", "later"])));
    }

    #[test]
    fn a_bot_file_changes_form_only_when_saved() {
        let home = std::env::temp_dir().join(format!("veloce-tools-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join("bots")).unwrap();
        let old = "name='a'\nprovider='p'\nmodel='m'\ntools=['read']\n";
        let file = home.join("bots/a.toml");
        std::fs::write(&file, old).unwrap();

        let config = Config::load(&home, None).unwrap();
        assert_eq!(
            config.bot("a").unwrap().tools,
            ["read", "subagent", "web_search"]
        );
        let stored = config.stored_bot("a").unwrap();
        assert_eq!(stored.tools, ["read", "subagent", "web_search"]);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), old);

        config.update_bot(&stored, None).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        let written: toml::Table = toml::from_str(&text).unwrap();
        let tools: Vec<&str> = written["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t.as_str().unwrap())
            .collect();
        assert_eq!(tools[0], "all");
        assert_eq!(tools.len(), TOOLS.len() - 2);
        assert!(!tools.contains(&"-read") && !tools.contains(&"-subagent"));
        let again = Config::load(&home, None).unwrap();
        assert_eq!(
            again.bot("a").unwrap().tools,
            ["read", "subagent", "web_search"]
        );
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_bot_file_that_does_not_read_leaves_out_this_bot_alone() {
        let home = std::env::temp_dir().join(format!("veloce-broken-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let project = home.join("project");
        for dir in ["bots", "personas", "project/bots"] {
            std::fs::create_dir_all(home.join(dir)).unwrap();
        }
        let write = |file: &str, text: &str| std::fs::write(home.join(file), text).unwrap();
        let good = |name: &str| format!("name='{name}'\nprovider='p'\nmodel='m'\n");
        write("bots/good.toml", &good("good"));
        write("bots/torn.toml", "name='torn'\nprovider=");
        write("bots/empty.toml", "");
        write("bots/typo.toml", &format!("{}modle='x'\n", good("typo")));
        write("bots/named.toml", &good("not/plain"));
        std::fs::write(home.join("bots/bytes.toml"), [0xff, 0xfe]).unwrap();

        let config = Config::load(&home, None).unwrap();
        assert_eq!(config.bots.keys().collect::<Vec<_>>(), ["good"]);
        let broken: Vec<_> = config.broken.keys().collect();
        assert_eq!(broken, ["bytes", "empty", "named", "torn", "typo"]);
        for (name, why) in &config.broken {
            assert!(why.contains(&format!("{name}.toml")), "{why}");
        }
        // It is not an unknown bot, and its name is not free.
        let why = config.bot("torn").unwrap_err().to_string();
        assert!(why.contains("torn.toml"), "{why}");
        let mut taken = config.bot("good").unwrap().clone();
        taken.name = "torn".into();
        assert!(config.create_bot(&home, &taken, "x").is_err());
        assert!(!home.join("personas/torn.md").exists());

        // The global bot does not stand in for a broken one of the project; a
        // good one of the project does for a broken global one.
        write("project/bots/good.toml", "name=");
        write("project/bots/torn.toml", &good("torn"));
        let config = Config::load(&home, Some(&project)).unwrap();
        assert!(config.bot("good").is_err());
        assert!(config.bot("torn").is_ok());

        // A persona a broken bot may share is not deleted with its owner.
        write("personas/good.md", "shared");
        write("bots/torn.toml", "name='torn'\npersona='good'\nprovider=");
        let config = Config::load(&home, None).unwrap();
        config.remove_bot("good").unwrap();
        assert!(home.join("personas/good.md").exists());
        // Repaired, the bot is back at the next load; broken, it can be deleted.
        write("bots/torn.toml", &good("torn"));
        assert!(Config::load(&home, None).unwrap().bot("torn").is_ok());
        config.remove_bot("typo").unwrap();
        assert!(!home.join("bots/typo.toml").exists());
        std::fs::remove_dir_all(home).unwrap();
    }

    /// A turn, a tick or a page loads the files while another saves one: a bot
    /// file seen half written would leave out the bot.
    #[test]
    fn a_bot_file_is_never_seen_half_written() {
        let home = std::env::temp_dir().join(format!("veloce-torn-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join("bots")).unwrap();
        let file = home.join("bots/a.toml");
        std::fs::write(&file, "name='a'\nprovider='p'\nmodel='m'\n").unwrap();
        let config = Config::load(&home, None).unwrap();
        let bot = config.stored_bot("a").unwrap();
        let over = std::sync::atomic::AtomicBool::new(false);
        let torn = std::thread::scope(|scope| {
            let reader = scope.spawn(|| {
                let mut torn = 0;
                while !over.load(std::sync::atomic::Ordering::Relaxed) {
                    let seen = Config::load(&home, None).unwrap();
                    torn += u32::from(seen.bot("a").is_err());
                }
                torn
            });
            for _ in 0..300 {
                config.update_bot(&bot, None).unwrap();
            }
            over.store(true, std::sync::atomic::Ordering::Relaxed);
            reader.join().unwrap()
        });
        assert_eq!(torn, 0, "loads that failed during a save");
        // Nothing is left beside the file.
        assert_eq!(std::fs::read_dir(home.join("bots")).unwrap().count(), 1);
        std::fs::remove_dir_all(home).unwrap();
    }

    /// The rights of a bot file and a link to it outlive a save.
    #[cfg(unix)]
    #[test]
    fn saving_a_bot_keeps_the_rights_and_the_link_of_its_file() {
        use std::os::unix::fs::PermissionsExt;

        let home = std::env::temp_dir().join(format!("veloce-link-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join("bots")).unwrap();
        let real = home.join("kept.toml");
        std::fs::write(&real, "name='a'\nprovider='p'\nmodel='m'\n").unwrap();
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o640)).unwrap();
        let link = home.join("bots/a.toml");
        std::os::unix::fs::symlink(&real, &link).unwrap();

        let config = Config::load(&home, None).unwrap();
        let mut bot = config.stored_bot("a").unwrap();
        bot.model = "other".into();
        config.update_bot(&bot, None).unwrap();
        assert!(link.symlink_metadata().unwrap().is_symlink());
        assert!(std::fs::read_to_string(&real).unwrap().contains("other"));
        let mode = real.metadata().unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o640);

        // Read-only, it is left alone (root writes everywhere).
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o440)).unwrap();
        if std::fs::OpenOptions::new().write(true).open(&real).is_err() {
            bot.model = "refused".into();
            assert!(config.update_bot(&bot, None).is_err());
            assert!(std::fs::read_to_string(&real).unwrap().contains("other"));
        }
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_bad_cron_table_is_left_out_alone_and_the_other_bots_load() {
        let home = std::env::temp_dir().join(format!("veloce-badcron-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join("bots")).unwrap();
        let write = |name: &str, text: &str| {
            std::fs::write(home.join("bots").join(format!("{name}.toml")), text).unwrap();
        };
        write("other", "name='other'\nprovider='p'\nmodel='m'\n");
        // A typo, a missing prompt, an unknown overlap, then a good job; and a
        // table after them, as the UI writes it.
        let a = "name='a'\nprovider='p'\nmodel='m'\ntools=['read']\n\
            [[cron]]\nname='typo'\nshedule='* * * * *'\nprompt='x'\n\
            [[cron]]\nname='noprompt'\nschedule='* * * * *'\n\
            [[cron]]\nname='queue'\nschedule='* * * * *'\nprompt='x'\non_overlap='queue'\n\
            [[cron]]\nname='good'\nschedule='0 9 * * 1'\nprompt='hello'\n\
            [appearance]\nbody='#000000'\naccent='#111111'\neyes='#222222'\ngrid=[]\n";
        write("a", a);

        let config = Config::load(&home, None).unwrap();
        assert!(config.bot("other").is_ok());
        let bot = config.bot("a").unwrap();
        let names: Vec<&str> = bot.cron.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["good"]);
        assert_eq!(bot.cron[0].prompt, "hello");
        assert_eq!(bot.tools, ["read", "subagent", "web_search"]);
        assert!(bot.appearance.is_some());
        let all = config.warnings.join("\n");
        assert_eq!(config.warnings.len(), 3, "{all}");
        for name in ["`typo`", "`noprompt`", "`queue`"] {
            assert!(all.contains(name) && all.contains("a.toml"), "{all}");
        }
        assert!(all.contains("shedule"), "{all}");
        // A change starts from the file as written: refused while it is wrong,
        // so that rewriting it drops no table.
        assert!(config.stored_bot("a").is_err());

        // `cron` that is not a list of tables: ignored, the bot still loads.
        write("a", "name='a'\nprovider='p'\nmodel='m'\ncron='daily'\n");
        let config = Config::load(&home, None).unwrap();
        assert!(config.bot("a").unwrap().cron.is_empty());
        assert_eq!(config.warnings.len(), 1, "{:?}", config.warnings);

        // A fault outside the jobs leaves out the bot, and it alone.
        write(
            "a",
            "name='a'\nprovider='p'\nmodel='m'\ncolour='red'\n[[cron]]\nname='x'\n",
        );
        let error = Config::load(&home, None)
            .unwrap()
            .bot("a")
            .unwrap_err()
            .to_string();
        assert!(error.contains("colour"), "{error}");
        std::fs::remove_dir_all(home).unwrap();
    }
}
