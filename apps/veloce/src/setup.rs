//! Providers and bots, set up from the command line: veloce writes the files.

use std::collections::BTreeMap;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{Context as _, Result, bail, ensure};
use inquire::{MultiSelect, Password, PasswordDisplayMode, Select, Text};
use toml_edit::{DocumentMut, Item, Table, value};
pub use veloce_core::config::TOOLS;
use veloce_core::config::{self, ProviderKind, built_in_providers};
use veloce_core::mcp_config::McpServer;
use veloce_core::{Config, Team};
use veloce_i18n::t;
use veloce_proto::{BotSpec, Effort, Profile, ProviderInfo};

use crate::install::Program;
use crate::out::{self, Style, Tone};

const POLICIES: &[(&str, Profile)] = &[
    ("strict", Profile::Strict),
    ("auto", Profile::Auto),
    ("smart", Profile::Smart),
    ("yolo", Profile::Yolo),
];

pub fn interactive() -> bool {
    std::io::stdin().is_terminal() && std::io::stdout().is_terminal()
}

fn global() -> Result<std::path::PathBuf> {
    config::global_dir().context(t!("app.no_home"))
}

fn key_of(config: &Config, provider: &str) -> Option<String> {
    config.providers.get(provider)?.api_key_env.clone()
}

fn has_key(var: &str) -> bool {
    config::secret(var).is_some()
}

/// One change of `config.toml` or `env` at a time: several windows may ask.
static FILES: Mutex<()> = Mutex::new(());

pub(crate) fn files() -> std::sync::MutexGuard<'static, ()> {
    FILES.lock().unwrap_or_else(|e| e.into_inner())
}

/// Longer than any real key.
const MAX_KEY: usize = 4096;

/// Variables that change what programs do: never taken for a key.
fn key_variable(var: &str) -> bool {
    var.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && var.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !["LD_", "DYLD_", "VELOCE_"]
            .iter()
            .any(|p| var.starts_with(p))
        && !["PATH", "HOME", "SHELL", "EDITOR", "USER"].contains(&var)
}

/// What `store_key` accepts, without writing: the variable and the key as
/// they would be kept.
pub fn check_key<'a>(var: &str, key: &'a str) -> Result<&'a str> {
    ensure!(key_variable(var), t!("setup.key.bad_variable", var = var));
    ensure!(!key.contains(['\n', '\r']), t!("setup.key.bad"));
    let key = key.trim_matches([' ', '\t']);
    ensure!(!key.is_empty(), t!("setup.key.blank"));
    ensure!(
        key.len() <= MAX_KEY && key.chars().all(|c| c.is_ascii_graphic()),
        t!("setup.key.bad")
    );
    Ok(key)
}

/// Writes a key in the env file and makes it usable at once. Nothing that could
/// add another line to the file gets through, and no message quotes the key.
pub fn store_key(global: &Path, var: &str, key: &str) -> Result<PathBuf> {
    let key = check_key(var, key)?;
    let _lock = files();
    store_checked(global, var, key)
}

/// `store_key` for a caller that holds `FILES` and has checked the key.
fn store_checked(global: &Path, var: &str, key: &str) -> Result<PathBuf> {
    crate::envfile::set(global, var, key)?;
    config::set_secret(var, key);
    Ok(global.join("env"))
}

/// Whether a provider can be used, as a tone and a sentence.
fn state(config: &Config, provider: &str) -> (Tone, String) {
    match config.providers.get(provider) {
        Some(p) if Program::of_kind(p.kind).is_some() => {
            let login = Program::of_kind(p.kind).map_or("", Program::login_name);
            (Tone::Ok, t!("setup.provider.subscription", login = login))
        }
        _ => match key_of(config, provider) {
            Some(var) if has_key(&var) => (Tone::Ok, t!("setup.provider.ready")),
            Some(var) => (Tone::Warn, t!("setup.provider.no_key", var = var)),
            None => (Tone::Ok, t!("setup.provider.keyless")),
        },
    }
}

/// Asks for a key and keeps it in the env file, for now and later.
fn ask_key(var: &str) -> Result<()> {
    let key = Password::new(&t!("setup.key.ask", var = var))
        .with_display_mode(PasswordDisplayMode::Masked)
        .without_confirmation()
        .prompt()?;
    let key = key.trim();
    if key.is_empty() {
        return Ok(());
    }
    let path = store_key(&global()?, var, key)?;
    println!("{}", t!("setup.key.saved", path = path.display()));
    Ok(())
}

pub fn pick_provider(config: &Config, current: Option<&str>) -> Result<String> {
    // The mock provider is only for trials.
    let names: Vec<&String> = config
        .providers
        .iter()
        .filter(|(name, p)| p.kind != ProviderKind::Mock || Some(name.as_str()) == current)
        .map(|(name, _)| name)
        .collect();
    let labels: Vec<String> = names
        .iter()
        .map(|name| format!("{name:<14} {}", state(config, name).1))
        .collect();
    let start = names
        .iter()
        .position(|n| Some(n.as_str()) == current)
        .unwrap_or(0);
    let picked = Select::new(&t!("setup.provider.pick"), labels)
        .with_starting_cursor(start)
        .with_page_size(12)
        .raw_prompt()?;
    let name = names[picked.index].clone();
    if let Some(var) = key_of(config, &name).filter(|var| !has_key(var)) {
        ask_key(&var)?;
    }
    Ok(name)
}

pub fn pick_model(config: &Config, provider: &str, current: Option<&str>) -> Result<String> {
    let listed = crate::block_on(async { Ok(config.models(provider).await?) });
    let mut models = listed.unwrap_or_else(|e| {
        eprintln!("{}", t!("setup.model.no_list", error = e));
        Vec::new()
    });
    let other = t!("setup.model.other");
    if !models.is_empty() {
        let start = models
            .iter()
            .position(|m| Some(m.as_str()) == current)
            .unwrap_or(0);
        models.push(other.clone());
        let picked = Select::new(&t!("setup.model.pick"), models)
            .with_starting_cursor(start)
            .with_page_size(15)
            .prompt()?;
        if picked != other {
            return Ok(picked);
        }
    }
    let typed = Text::new(&t!("setup.model.type"))
        .with_initial_value(current.unwrap_or_default())
        .prompt()?;
    let typed = typed.trim().to_owned();
    ensure!(!typed.is_empty(), t!("app.init.empty_model"));
    Ok(typed)
}

pub fn known(config: &Config, provider: &str) -> Result<()> {
    let choices: Vec<&str> = config.providers.keys().map(String::as_str).collect();
    ensure!(
        config.providers.contains_key(provider),
        t!(
            "app.init.unknown_provider",
            provider = provider,
            choices = choices.join(", ")
        )
    );
    Ok(())
}

/// Provider and model from the flags, asking for what is missing.
fn provider_and_model(
    config: &Config,
    provider: Option<String>,
    model: Option<String>,
    current: Option<&BotSpec>,
) -> Result<(String, String)> {
    let provider = match provider {
        Some(name) => name,
        // `--model` alone keeps the provider of the bot.
        None => match (current, &model) {
            (Some(bot), Some(_)) => bot.provider.clone(),
            _ => {
                ensure!(interactive(), t!("setup.need_flags"));
                pick_provider(config, current.map(|b| b.provider.as_str()))?
            }
        },
    };
    known(config, &provider)?;
    let model = match model {
        Some(model) => model,
        None => {
            ensure!(interactive(), t!("setup.need_flags"));
            let same = current.filter(|b| b.provider == provider);
            pick_model(config, &provider, same.map(|b| b.model.as_str()))?
        }
    };
    ensure!(!model.trim().is_empty(), t!("app.init.empty_model"));
    Ok((provider, model))
}

fn every_tool() -> Vec<String> {
    TOOLS.iter().map(|tool| (*tool).to_owned()).collect()
}

/// `none` alone means no tool, `all` alone every one.
pub fn tool_list(tools: Vec<String>) -> Result<Vec<String>> {
    if tools == ["none"] {
        return Ok(Vec::new());
    }
    if tools == ["all"] {
        return Ok(every_tool());
    }
    for tool in &tools {
        ensure!(
            TOOLS.contains(&tool.as_str()),
            t!(
                "setup.unknown_tool",
                tool = tool,
                choices = TOOLS.join(", ")
            )
        );
    }
    Ok(tools)
}

fn pick_tools(current: &[String]) -> Result<Vec<String>> {
    let checked: Vec<usize> = (0..TOOLS.len())
        .filter(|&i| current.iter().any(|t| t == TOOLS[i]))
        .collect();
    let picked = MultiSelect::new(&t!("setup.tools.pick"), TOOLS.to_vec())
        .with_default(&checked)
        .with_page_size(TOOLS.len())
        .prompt()?;
    Ok(picked.into_iter().map(str::to_owned).collect())
}

#[derive(Default)]
pub struct New {
    pub name: Option<String>,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub persona: Option<String>,
    pub tools: Option<Vec<String>>,
    pub policy: Option<Profile>,
}

pub fn new_bot(team: &Team, new: New) -> Result<()> {
    let config = team.config()?;
    // Without the provider, this is someone at the keyboard: ask the rest too.
    let guided = new.provider.is_none() && interactive();
    let name = match new.name {
        Some(name) => name,
        None => {
            ensure!(interactive(), t!("setup.need_name"));
            Text::new(&t!("setup.name")).prompt()?.trim().to_owned()
        }
    };
    config.readable(&name)?;
    ensure!(
        !config.bots.contains_key(&name),
        t!("setup.exists", name = name)
    );
    let (provider, model) = provider_and_model(&config, new.provider, new.model, None)?;
    let persona = match new.persona {
        Some(persona) => persona,
        None if guided => Text::new(&t!("setup.persona")).prompt()?,
        None => String::new(),
    };
    let tools = match new.tools {
        Some(tools) => tool_list(tools)?,
        None => {
            let all = every_tool();
            if guided { pick_tools(&all)? } else { all }
        }
    };
    let spec = BotSpec {
        persona: Some(name.clone()),
        name,
        provider,
        model,
        max_tokens: None,
        tools,
        policy: new.policy.unwrap_or_default(),
        judge_model: None,
        mcp: Vec::new(),
        reasoning: None,
        role: None,
        voice: None,
        cron: Vec::new(),
        appearance: None,
        can_create_bots: false,
        parent: None,
        context_window: None,
        light_model: None,
        reflect_every: None,
    };
    let root = create_bot(team, &config, &spec, &persona)?;
    println!(
        "{}",
        t!("app.bot.created", name = spec.name, path = root.display())
    );
    Ok(())
}

/// Writes a new bot in the project if there is one; returns where.
pub fn create_bot<'a>(
    team: &'a Team,
    config: &Config,
    spec: &BotSpec,
    persona: &str,
) -> Result<&'a Path> {
    let root = team.project.as_ref().unwrap_or(&team.global);
    config.create_bot(root, spec, persona)?;
    Ok(root)
}

/// Models of the previous provider mean nothing to the new one.
fn switch(bot: &mut BotSpec, provider: String, model: String) {
    if bot.provider != provider {
        if bot.light_model.is_some() || bot.judge_model.is_some() {
            println!("{}", t!("setup.model.side_reset"));
        }
        (bot.light_model, bot.judge_model, bot.context_window) = (None, None, None);
    }
    (bot.provider, bot.model) = (provider, model);
}

fn save(team: &Team, bot: &BotSpec, persona: Option<&str>) -> Result<()> {
    team.config()?.update_bot(bot, persona)?;
    println!("{}", t!("setup.saved", name = bot.name));
    Ok(())
}

pub fn model(
    team: &Team,
    name: &str,
    provider: Option<String>,
    model: Option<String>,
) -> Result<()> {
    let config = team.config()?;
    let mut bot = config.stored_bot(name)?;
    let (provider, model) = provider_and_model(&config, provider, model, Some(&bot))?;
    switch(&mut bot, provider, model);
    save(team, &bot, None)?;
    println!("{}: {}/{}", bot.name, bot.provider, bot.model);
    Ok(())
}

#[derive(Default)]
pub struct Change {
    pub persona: Option<String>,
    pub tools: Option<Vec<String>>,
    pub policy: Option<Profile>,
    /// An empty text removes it.
    pub light_model: Option<String>,
    pub judge_model: Option<String>,
    pub can_create_bots: Option<bool>,
    pub reasoning: Option<Level>,
}

/// A reasoning level as typed; `None` inside is the model's own default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Level(pub Option<Effort>);

pub fn parse_reasoning(name: &str) -> Result<Level, String> {
    if name == "default" {
        return Ok(Level(None));
    }
    name.parse()
        .map(|level| Level(Some(level)))
        .map_err(|_| t!("app.parse.reasoning"))
}

/// As typed to choose it, or the translation of "default".
pub fn level_name(level: Option<Effort>) -> String {
    level.map_or_else(|| t!("setup.model.default"), |l| l.as_str().to_owned())
}

pub fn set(team: &Team, name: &str, change: Change) -> Result<()> {
    let mut bot = team.config()?.stored_bot(name)?;
    let Change {
        persona,
        tools,
        policy,
        light_model,
        judge_model,
        can_create_bots,
        reasoning,
    } = change;
    if persona.is_none()
        && tools.is_none()
        && policy.is_none()
        && light_model.is_none()
        && judge_model.is_none()
        && can_create_bots.is_none()
        && reasoning.is_none()
    {
        ensure!(interactive(), t!("setup.nothing_to_set"));
        return menu(team, name);
    }
    if let Some(tools) = tools {
        bot.tools = tool_list(tools)?;
    }
    if let Some(policy) = policy {
        bot.policy = policy;
    }
    let optional = |text: String| Some(text).filter(|t| !t.is_empty());
    if let Some(light) = light_model {
        bot.light_model = optional(light);
    }
    if let Some(judge) = judge_model {
        bot.judge_model = optional(judge);
    }
    if let Some(create) = can_create_bots {
        bot.can_create_bots = create;
    }
    if let Some(Level(level)) = reasoning {
        bot.reasoning = level;
    }
    save(team, &bot, persona.as_deref())
}

/// A second model of the same provider, or none.
fn pick_side(config: &Config, bot: &BotSpec, current: Option<&str>) -> Result<Option<String>> {
    let default = t!("setup.model.default");
    let choose = t!("setup.model.choose");
    let picked = Select::new(&t!("setup.model.side"), vec![default, choose.clone()]).prompt()?;
    if picked != choose {
        return Ok(None);
    }
    pick_model(config, &bot.provider, current).map(Some)
}

/// Settings of a bot, one at a time, each saved at once. Esc leaves.
pub fn menu(team: &Team, name: &str) -> Result<()> {
    loop {
        let config = team.config()?;
        let mut bot = config.stored_bot(name)?;
        let none = || t!("setup.model.default");
        let policy = POLICIES
            .iter()
            .find(|(_, p)| *p == bot.policy)
            .map_or("", |(n, _)| n);
        let entries = vec![
            t!(
                "setup.menu.model",
                value = format!("{}/{}", bot.provider, bot.model)
            ),
            t!("setup.menu.persona"),
            t!("setup.menu.tools", value = bot.tools.join(", ")),
            t!("setup.menu.policy", value = policy),
            t!(
                "setup.menu.light",
                value = bot.light_model.clone().unwrap_or_else(none)
            ),
            t!(
                "setup.menu.judge",
                value = bot.judge_model.clone().unwrap_or_else(none)
            ),
            t!("setup.menu.create", value = bot.can_create_bots),
            t!("setup.menu.reasoning", value = level_name(bot.reasoning)),
            t!("setup.menu.done"),
        ];
        let Some(picked) = Select::new(&t!("setup.menu.title", name = name), entries)
            .with_page_size(9)
            .raw_prompt_skippable()?
        else {
            return Ok(());
        };
        let mut persona = None;
        match picked.index {
            0 => {
                let (provider, model) = provider_and_model(&config, None, None, Some(&bot))?;
                switch(&mut bot, provider, model);
            }
            1 => {
                let current = config.persona(&bot)?;
                let text = Text::new(&t!("setup.persona"))
                    .with_initial_value(&current.replace('\n', " "))
                    .prompt()?;
                persona = Some(text);
            }
            2 => bot.tools = pick_tools(&bot.tools)?,
            3 => {
                let names: Vec<&str> = POLICIES.iter().map(|(n, _)| *n).collect();
                let choice = Select::new(&t!("setup.policy"), names).raw_prompt()?;
                bot.policy = POLICIES[choice.index].1;
            }
            4 => bot.light_model = pick_side(&config, &bot, bot.light_model.as_deref())?,
            5 => bot.judge_model = pick_side(&config, &bot, bot.judge_model.as_deref())?,
            6 => bot.can_create_bots = !bot.can_create_bots,
            7 => {
                let levels: Vec<Option<Effort>> =
                    std::iter::once(None).chain(Effort::ALL.map(Some)).collect();
                let labels: Vec<String> = levels.iter().map(|l| level_name(*l)).collect();
                let start = levels.iter().position(|l| *l == bot.reasoning);
                let choice = Select::new(&t!("setup.reasoning"), labels)
                    .with_starting_cursor(start.unwrap_or(0))
                    .raw_prompt()?;
                bot.reasoning = levels[choice.index];
            }
            _ => return Ok(()),
        }
        save(team, &bot, persona.as_deref())?;
    }
}

pub fn show(team: &Team, name: &str) -> Result<()> {
    let config = team.config()?;
    let bot = config.stored_bot(name)?;
    // As in the file: a list of names copied into one would not keep the cuts.
    print!("{}", config::bot_text(&bot)?);
    if bot.reasoning.is_none() {
        println!("# reasoning: {}", level_name(None));
    }
    println!("\n{}", config.persona(&bot)?);
    println!("\n# {}", config.bot_file(name)?.display());
    Ok(())
}

pub fn pick_bot(config: &Config) -> Result<String> {
    ensure!(interactive(), t!("setup.need_name"));
    let names: Vec<&String> = config.bots.keys().collect();
    ensure!(!names.is_empty(), t!("app.bot.none"));
    let labels: Vec<String> = config
        .bots
        .values()
        .map(|b| format!("{:<14} {}/{}", b.name, b.provider, b.model))
        .collect();
    let picked = Select::new(&t!("setup.pick_bot"), labels).raw_prompt()?;
    Ok(names[picked.index].clone())
}

pub fn providers() -> Result<()> {
    let config = crate::load()?;
    let style = Style::detect();
    let mut rows = Vec::new();
    for (name, provider) in &config.providers {
        if provider.kind != ProviderKind::Mock {
            let (tone, text) = state(&config, name);
            rows.push(vec![style.symbol(tone), style.bold(name), text]);
        }
    }
    print!("{}", out::table(&rows));
    Ok(())
}

pub fn models(provider: &str) -> Result<()> {
    let config = crate::load()?;
    known(&config, provider)?;
    for model in crate::block_on(async { Ok(config.models(provider).await?) })? {
        println!("{model}");
    }
    Ok(())
}

pub fn key(provider: &str) -> Result<()> {
    let config = crate::load()?;
    known(&config, provider)?;
    let var = key_of(&config, provider)
        .with_context(|| t!("setup.key.not_needed", provider = provider))?;
    if interactive() {
        return ask_key(&var);
    }
    // For scripts: the key on stdin, never as an argument.
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    ensure!(!line.trim().is_empty(), t!("setup.key.empty"));
    let path = store_key(&global()?, &var, line.trim())?;
    println!("{}", t!("setup.key.saved", path = path.display()));
    Ok(())
}

/// The kind as written in `config.toml`.
pub(crate) fn kind_name(kind: ProviderKind) -> &'static str {
    match kind {
        ProviderKind::OpenAi => "openai",
        ProviderKind::OpencodeZen => "opencode-zen",
        ProviderKind::Anthropic => "anthropic",
        ProviderKind::Gemini => "gemini",
        ProviderKind::ClaudeCode => "claude-code",
        ProviderKind::MistralVibe => "mistral-vibe",
        ProviderKind::Mock => "mock",
    }
}

/// What an interface may know of a provider: never its key.
pub fn provider_info(config: &Config, name: &str) -> Option<ProviderInfo> {
    let provider = config.providers.get(name)?;
    Some(ProviderInfo {
        name: name.to_owned(),
        kind: kind_name(provider.kind).to_owned(),
        builtin: built_in_providers().contains_key(name),
        base_url: provider.base_url.clone(),
        key_env: provider.api_key_env.clone(),
        has_key: provider.api_key_env.as_deref().is_some_and(has_key),
    })
}

/// The providers to offer; the mock one is only for trials.
pub fn provider_infos(config: &Config) -> Vec<ProviderInfo> {
    config
        .providers
        .keys()
        .filter_map(|name| provider_info(config, name))
        .filter(|p| p.kind != kind_name(ProviderKind::Mock))
        .collect()
}

pub struct Custom {
    pub name: String,
    pub url: Option<String>,
    pub kind: String,
    pub key_env: Option<String>,
    pub no_key: bool,
    pub session_header: Option<String>,
}

fn read_config(path: &Path) -> Result<DocumentMut> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.into()),
    };
    text.parse()
        .with_context(|| t!("setup.provider.bad_config", path = path.display()))
}

pub fn check_provider(name: &str, kind: &str) -> Result<()> {
    ensure!(
        !name.is_empty()
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'),
        t!("setup.provider.bad_name")
    );
    ensure!(
        ["openai", "anthropic", "gemini"].contains(&kind),
        t!("setup.provider.bad_kind")
    );
    Ok(())
}

pub fn default_key_env(name: &str) -> String {
    format!("{}_API_KEY", name.to_uppercase().replace('-', "_"))
}

/// Adds a provider to the global config. `key_env` is taken as it is: none
/// means that the endpoint needs no key.
pub fn declare_provider(global: &Path, custom: &Custom) -> Result<()> {
    let name = &custom.name;
    check_provider(name, &custom.kind)?;
    let _lock = files();
    let path = global.join("config.toml");
    let mut document = read_config(&path)?;
    let providers = document
        .entry("providers")
        .or_insert_with(|| {
            let mut table = Table::new();
            table.set_implicit(true);
            Item::Table(table)
        })
        .as_table_mut()
        .with_context(|| t!("setup.provider.bad_config", path = path.display()))?;
    ensure!(
        !providers.contains_key(name),
        t!("setup.provider.declared", name = name)
    );
    let mut table = Table::new();
    table["kind"] = value(&custom.kind);
    if let Some(url) = &custom.url {
        table["base_url"] = value(url.trim());
    }
    if let Some(var) = &custom.key_env {
        table["api_key_env"] = value(var);
    }
    if let Some(header) = &custom.session_header {
        table["session_header"] = value(header);
    }
    providers.insert(name, Item::Table(table));
    std::fs::create_dir_all(global)?;
    write_atomic(&path, &document.to_string())?;
    Ok(())
}

pub fn add_provider(mut custom: Custom) -> Result<()> {
    check_provider(&custom.name, &custom.kind)?;
    if custom.url.is_none() && custom.kind == "openai" {
        ensure!(interactive(), t!("setup.provider.need_url"));
        custom.url = Some(Text::new(&t!("setup.provider.url")).prompt()?);
    }
    custom.key_env = (!custom.no_key).then(|| {
        custom
            .key_env
            .take()
            .unwrap_or_else(|| default_key_env(&custom.name))
    });
    declare_provider(&global()?, &custom)?;
    println!("{}", t!("setup.provider.added", name = custom.name));
    if let Some(var) = custom.key_env.filter(|var| !has_key(var)) {
        if interactive() {
            ask_key(&var)?;
        } else {
            println!("{}", t!("setup.provider.no_key", var = var));
        }
    }
    Ok(())
}

/// Removes a declared provider from the global config; one that no bot needs.
pub fn undeclare_provider(config: &Config, global: &Path, name: &str) -> Result<()> {
    let _lock = files();
    let path = global.join("config.toml");
    let mut document = read_config(&path)?;
    let declared = document
        .get_mut("providers")
        .and_then(Item::as_table_mut)
        .filter(|table| table.contains_key(name));
    let Some(providers) = declared else {
        if built_in_providers().contains_key(name) {
            bail!(t!("setup.provider.built_in", name = name));
        }
        bail!(t!("app.bot.unknown_provider", provider = name));
    };
    // A built-in provider stays available without its declaration.
    if !built_in_providers().contains_key(name) {
        let users: Vec<&str> = config
            .bots
            .values()
            .filter(|b| b.provider == name)
            .map(|b| b.name.as_str())
            .collect();
        ensure!(
            users.is_empty(),
            t!(
                "setup.provider.in_use",
                name = name,
                bots = users.join(", ")
            )
        );
    }
    providers.remove(name);
    write_atomic(&path, &document.to_string())?;
    Ok(())
}

pub fn remove_provider(name: &str) -> Result<()> {
    undeclare_provider(&crate::load()?, &global()?, name)?;
    println!("{}", t!("setup.provider.removed", name = name));
    Ok(())
}

// ---- MCP servers: `[mcp.<name>]` of config.toml, and `mcp = [...]` of the bots ----

/// Most arguments of a server, and the longest value of one.
const MCP_ARGS_MAX: usize = 64;
const MCP_VALUE_MAX: usize = 4096;

/// Writes `text` to `path` so that nobody reads half of it: a file aside, with
/// the permissions of the old one (private if there is none), then `rename`. A
/// link is followed: it stays one.
pub(crate) fn write_atomic(path: &Path, text: &str) -> Result<()> {
    use std::io::Write as _;
    let real = path.canonicalize();
    let path = real.as_deref().unwrap_or(path);
    let dir = path.parent().context("no folder")?;
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    let mode = {
        use std::os::unix::fs::PermissionsExt as _;
        path.metadata()
            .map_or(0o600, |meta| meta.permissions().mode() & 0o777)
    };
    let staged = dir.join(format!(
        ".{}.new-{}",
        path.file_name().unwrap_or_default().to_string_lossy(),
        std::process::id()
    ));
    let _ = std::fs::remove_file(&staged);
    let written = (|| -> Result<()> {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, mode);
        let mut file = options.open(&staged)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            // The umask may have taken some of it away.
            file.set_permissions(std::fs::Permissions::from_mode(mode))?;
        }
        std::fs::rename(&staged, path)?;
        Ok(())
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&staged);
    }
    written
}

/// What the human gave for a server that the file format cannot check.
pub(crate) fn check_mcp_server(name: &str, server: &McpServer) -> Result<()> {
    let bad = |error: String| anyhow::anyhow!(t!("setup.mcp.bad_config", error = error));
    server.check(name).map_err(bad)?;
    if let Some(url) = &server.url {
        ensure!(
            url.len() <= MCP_VALUE_MAX
                && reqwest::Url::parse(url).is_ok_and(|u| {
                    u.host_str().is_some() && u.username().is_empty() && u.password().is_none()
                }),
            t!("setup.mcp.bad_url")
        );
        veloce_mcp::check_url(url).map_err(bad)?;
    }
    veloce_mcp::check_globs(&server.allow_tools).map_err(bad)?;
    veloce_mcp::check_globs(&server.deny_tools).map_err(bad)?;
    let long = |text: &String| text.len() > MCP_VALUE_MAX;
    let too_long = server.args.len() > MCP_ARGS_MAX
        || server.args.iter().any(long)
        || server.command.as_ref().is_some_and(long)
        || server.env.iter().any(|(k, v)| long(k) || long(v))
        || server
            .allow_tools
            .iter()
            .chain(&server.deny_tools)
            .any(long)
        || server.scopes.iter().any(long)
        || server.client_id.as_ref().is_some_and(long);
    ensure!(!too_long, t!("setup.mcp.too_long"));
    Ok(())
}

/// Short fingerprint of the text of `[mcp.<name>]` as the file holds it: a
/// change made by hand in the meantime shows as another one.
fn mcp_revision(document: &DocumentMut, name: &str) -> Option<String> {
    let item = document.get("mcp")?.as_table_like()?.get(name)?;
    let digest = aws_lc_rs::digest::digest(
        &aws_lc_rs::digest::SHA256,
        item.to_string().trim().as_bytes(),
    );
    Some(
        digest.as_ref()[..8]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect(),
    )
}

/// Revision of every `[mcp.*]` table of the global config.
pub fn mcp_revisions(global: &Path) -> Result<BTreeMap<String, String>> {
    let document = read_config(&global.join("config.toml"))?;
    let names: Vec<String> = document
        .get("mcp")
        .and_then(Item::as_table_like)
        .map(|t| t.iter().map(|(k, _)| k.to_owned()).collect())
        .unwrap_or_default();
    Ok(names
        .into_iter()
        .filter_map(|n| mcp_revision(&document, &n).map(|r| (n, r)))
        .collect())
}

fn mcp_table_like(document: &mut DocumentMut) -> Result<&mut dyn toml_edit::TableLike> {
    document
        .entry("mcp")
        .or_insert_with(|| {
            let mut table = Table::new();
            table.set_implicit(true);
            Item::Table(table)
        })
        .as_table_like_mut()
        .context(t!("setup.mcp.bad_file"))
}

/// Writes `[mcp.<name>]` and the secrets it needs. `revision` is the one the
/// caller read before: `None` creates (and refuses a name that exists). The
/// secrets go first, then the file, once the result has been checked: a
/// refused write leaves the file as it was. Returns the new revision.
pub fn save_mcp(
    global: &Path,
    name: &str,
    server: &McpServer,
    secrets: &BTreeMap<String, String>,
    revision: Option<&str>,
) -> Result<String> {
    check_mcp_server(name, server)?;
    let wanted = server.variables();
    for (var, key) in secrets {
        ensure!(
            wanted.contains(&var.as_str()),
            t!("setup.mcp.secret_unused", var = var)
        );
        check_key(var, key)?;
    }
    let _lock = files();
    let path = global.join("config.toml");
    let mut document = read_config(&path)?;
    match (revision, mcp_revision(&document, name)) {
        (None, Some(_)) => bail!(t!("setup.mcp.exists", name = name)),
        (Some(_), None) => bail!(t!("setup.mcp.unknown", name = name)),
        (Some(asked), Some(current)) if asked != current => bail!(t!("setup.mcp.stale")),
        _ => {}
    }
    let text = server.toml_text().map_err(|e| anyhow::anyhow!(e))?;
    let mut table = text.parse::<DocumentMut>()?.into_table();
    // Positions mean something only inside the document they come from.
    table.set_position(None);
    for (_, child) in table.iter_mut() {
        if let Some(sub) = child.as_table_mut() {
            sub.set_position(None);
        }
    }
    let mcp = mcp_table_like(&mut document)?;
    if let Some(old) = mcp.get(name).and_then(Item::as_table) {
        // The header stays where it was, with the comments above it.
        *table.decor_mut() = old.decor().clone();
        table.set_position(old.position());
    }
    mcp.insert(name, Item::Table(table));
    let text = document.to_string();
    veloce_core::config::check_global_text(&path, &text)
        .map_err(|e| anyhow::anyhow!(t!("setup.mcp.invalid_file", error = e)))?;
    let written: DocumentMut = text.parse()?;
    let new_revision = mcp_revision(&written, name).context(t!("setup.mcp.bad_file"))?;
    for (var, key) in secrets {
        store_checked(global, var, check_key(var, key)?)?;
    }
    write_atomic(&path, &text)?;
    Ok(new_revision)
}

/// Adds or removes `server` in the `mcp = [...]` of a bot file, and nothing
/// else in it. Returns whether the file changed. For a caller holding `FILES`.
fn set_bot_mcp(file: &Path, server: &str, on: bool) -> Result<bool> {
    let mut document = read_config(file)?;
    let listed = document
        .get("mcp")
        .and_then(Item::as_array)
        .is_some_and(|a| a.iter().any(|v| v.as_str() == Some(server)));
    if listed == on {
        return Ok(false);
    }
    if on {
        let item = document
            .entry("mcp")
            .or_insert_with(|| value(toml_edit::Array::new()));
        item.as_array_mut()
            .context(t!("setup.mcp.bad_file"))?
            .push(server);
    } else {
        let array = document
            .get_mut("mcp")
            .and_then(Item::as_array_mut)
            .context(t!("setup.mcp.bad_file"))?;
        array.retain(|v| v.as_str() != Some(server));
        if array.is_empty() {
            document.remove("mcp");
        }
    }
    write_atomic(file, &document.to_string())?;
    Ok(true)
}

/// `mcp.enable`: gives a bot a server, or takes it away.
pub fn enable_mcp(config: &Config, bot: &str, server: &str, on: bool) -> Result<()> {
    if on {
        ensure!(
            config.mcp.contains_key(server),
            t!("setup.mcp.unknown", name = server)
        );
    }
    // Not `config.bot()`: a bot that names a server no longer declared must
    // still be fixable.
    let file = config.bot_file(bot)?;
    // Always in this order.
    let _bots = config::bot_files();
    let _lock = files();
    set_bot_mcp(&file, server, on)?;
    Ok(())
}

/// "Always allow" on the request of an MCP tool: adds `allow` for exactly this
/// tool (every argument) to the `policy.toml` of the user. The server is never
/// covered, and nothing else than an external tool: the name must be
/// `mcp__<server>__<tool>`, and not the bridge of the Claude Code provider.
/// `false` if the rule was already there.
pub fn allow_tool(global: &Path, name: &str) -> Result<bool> {
    use toml_edit::{ArrayOfTables, Item, Table, value};
    let external = name
        .strip_prefix("mcp__")
        .and_then(|rest| rest.split_once("__"))
        .is_some_and(|(server, tool)| !server.is_empty() && server != "veloce" && !tool.is_empty());
    ensure!(external, "`{name}` is not a tool of an MCP server");
    let _lock = files();
    let path = global.join("policy.toml");
    let mut document = read_config(&path)?;
    let known = |rule: &toml_edit::Table| {
        rule.get("tool").and_then(Item::as_str) == Some(name)
            && rule.get("pattern").and_then(Item::as_str) == Some("*")
            && rule.get("action").and_then(Item::as_str) == Some("allow")
    };
    let already = match document.get("rules") {
        Some(Item::ArrayOfTables(rules)) => rules.iter().any(known),
        Some(Item::Value(toml_edit::Value::Array(rules))) => rules.iter().any(|r| {
            r.as_inline_table()
                .is_some_and(|t| known(&t.clone().into_table()))
        }),
        _ => false,
    };
    if already {
        return Ok(false);
    }
    let mut rule = Table::new();
    rule["tool"] = value(name);
    rule["pattern"] = value("*");
    rule["action"] = value("allow");
    match document.get_mut("rules") {
        Some(Item::ArrayOfTables(rules)) => rules.push(rule),
        Some(Item::Value(toml_edit::Value::Array(rules))) => rules.push(rule.into_inline_table()),
        Some(_) => bail!("`rules` in policy.toml is not a list"),
        None => {
            let mut rules = ArrayOfTables::new();
            rules.push(rule);
            document["rules"] = Item::ArrayOfTables(rules);
        }
    }
    write_atomic(&path, &document.to_string())?;
    Ok(true)
}

/// `mcp.delete`: takes the server out of the bots that name it (global and of
/// the project), then drops its table. The bots go first: a bot that names a
/// server the config does not declare does not load. Returns their names.
pub fn delete_mcp(global: &Path, project: Option<&Path>, name: &str) -> Result<Vec<String>> {
    let _bots = config::bot_files();
    let _lock = files();
    let path = global.join("config.toml");
    let mut document = read_config(&path)?;
    ensure!(
        mcp_revision(&document, name).is_some(),
        t!("setup.mcp.unknown", name = name)
    );
    // Bots are read from the files, not from `Config`: a bot that does not load
    // must not stop the others from being cleaned.
    let mut cleaned = Vec::new();
    for root in std::iter::once(global).chain(project) {
        let Ok(entries) = std::fs::read_dir(root.join("bots")) else {
            continue;
        };
        let mut files: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        files.sort();
        for file in files
            .into_iter()
            .filter(|f| f.extension().is_some_and(|e| e == "toml"))
        {
            // A damaged file is left to the human: once mended, a server it
            // names that is gone does not keep the bot from loading.
            if read_config(&file).is_err() {
                continue;
            }
            if set_bot_mcp(&file, name, false)? {
                let bot = file.file_stem().unwrap_or_default().to_string_lossy();
                cleaned.push(bot.into_owned());
            }
        }
    }
    mcp_table_like(&mut document)?.remove(name);
    let text = document.to_string();
    veloce_core::config::check_global_text(&path, &text)
        .map_err(|e| anyhow::anyhow!(t!("setup.mcp.invalid_file", error = e)))?;
    write_atomic(&path, &text)?;
    Ok(cleaned)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whether `write` waits for `held` to be let go.
    fn waits_for<T>(held: T, write: impl FnOnce() + Send + 'static) -> bool {
        let writing = std::thread::spawn(write);
        std::thread::sleep(std::time::Duration::from_millis(200));
        let waited = !writing.is_finished();
        drop(held);
        writing.join().unwrap();
        waited
    }

    #[test]
    fn two_changes_of_a_file_take_turns() {
        let home = scratch("turns");
        std::fs::create_dir_all(home.join("bots")).unwrap();
        let config = "[providers.mock]\nkind = \"mock\"\n[mcp.one]\ncommand = \"x\"\n";
        std::fs::write(home.join("config.toml"), config).unwrap();
        let bot = "name = \"a\"\nprovider = \"mock\"\nmodel = \"m\"\n";
        std::fs::write(home.join("bots/a.toml"), bot).unwrap();
        let loaded = Config::load(&home, None).unwrap();
        // The editor of the bot is saving: its MCP servers wait.
        assert!(waits_for(config::bot_files(), move || {
            enable_mcp(&loaded, "a", "one", true).unwrap();
        }));
        let global = home.clone();
        assert!(waits_for(config::bot_files(), move || {
            assert_eq!(delete_mcp(&global, None, "one").unwrap(), ["a"]);
        }));
        // A provider is being saved: the voice, in the same file, waits.
        let path = home.join("config.toml");
        assert!(waits_for(files(), move || {
            crate::voice::settings::save(&path, &Default::default()).unwrap();
        }));
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_damaged_bot_does_not_keep_a_server_from_being_deleted() {
        let home = scratch("damaged");
        std::fs::create_dir_all(home.join("bots")).unwrap();
        let config = "[mcp.one]\ncommand = \"x\"\n";
        std::fs::write(home.join("config.toml"), config).unwrap();
        for bot in ["a", "z"] {
            let text = format!("name = \"{bot}\"\nmcp = [\"one\"]\n");
            std::fs::write(home.join(format!("bots/{bot}.toml")), text).unwrap();
        }
        let damaged = "name = \"m\nmcp = [\"one\"]\n";
        std::fs::write(home.join("bots/m.toml"), damaged).unwrap();
        assert_eq!(delete_mcp(&home, None, "one").unwrap(), ["a", "z"]);
        let left = std::fs::read_to_string(home.join("config.toml")).unwrap();
        assert!(!left.contains("one"), "{left}");
        // It is for the human to mend.
        let kept = std::fs::read_to_string(home.join("bots/m.toml")).unwrap();
        assert_eq!(kept, damaged);
        std::fs::remove_dir_all(home).unwrap();
    }

    /// `config.toml` is replaced whole: written in place, a full disk would
    /// leave it empty, and an empty one is valid.
    #[cfg(unix)]
    #[test]
    fn a_provider_is_saved_without_emptying_the_file_first() {
        use std::os::unix::fs::MetadataExt as _;
        let home = scratch("whole");
        let real = home.join("real.toml");
        let path = home.join("config.toml");
        std::fs::write(&real, "# mine\n").unwrap();
        // A link to a file kept elsewhere stays a link.
        std::os::unix::fs::symlink(&real, &path).unwrap();
        let file = || std::fs::metadata(&path).unwrap().ino();
        let custom = Custom {
            name: "local".into(),
            kind: "openai".into(),
            url: Some("http://127.0.0.1:1/v1".into()),
            key_env: None,
            no_key: true,
            session_header: None,
        };
        let mut before = file();
        declare_provider(&home, &custom).unwrap();
        assert_ne!(file(), before);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("# mine") && text.contains("[providers.local]"));
        before = file();
        let config = Config::load(&home, None).unwrap();
        undeclare_provider(&config, &home, "local").unwrap();
        assert_ne!(file(), before);
        assert!(path.symlink_metadata().unwrap().is_symlink());
        std::fs::remove_dir_all(home).unwrap();
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("veloce-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn always_allow_adds_one_rule_for_the_tool_and_nothing_wider() {
        use veloce_policy::{Access, Decision, Policy};
        use veloce_proto::Profile;
        let dir = scratch("allow-a");
        let path = dir.join("policy.toml");
        let old = "# mine\n[[rules]]\ntool = \"shell\"\npattern = \"rm *\"\naction = \"deny\"\n";
        std::fs::write(&path, old).unwrap();
        assert!(allow_tool(&dir, "mcp__github__create_issue").unwrap());
        // Once is enough, and what was there stays.
        assert!(!allow_tool(&dir, "mcp__github__create_issue").unwrap());
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.starts_with(old), "{text}");
        assert_eq!(text.matches("[[rules]]").count(), 2);
        let mut policy = Policy::new(Profile::Auto, dir.clone(), "/nowhere".into());
        policy.add_rules(&text, true).unwrap();
        let access = |tool: &str| Access::External {
            server: "github".into(),
            tool: tool.into(),
        };
        assert_eq!(
            policy.evaluate("mcp__github__create_issue", &access("create_issue")),
            Decision::Allow
        );
        // Not the other tools of the server.
        assert!(matches!(
            policy.evaluate("mcp__github__delete_repo", &access("delete_repo")),
            Decision::Ask(_)
        ));
        // Without a file: the file is created, private.
        let other = scratch("allow-b");
        assert!(allow_tool(&other, "mcp__a__b").unwrap());
        assert!(other.join("policy.toml").is_file());
    }

    #[test]
    fn always_allow_refuses_what_is_not_an_external_tool() {
        let dir = scratch("allow-c");
        for name in [
            "shell",
            "mcp__veloce__read",
            "mcp__github",
            "mcp____x",
            "mcp__a__",
        ] {
            assert!(allow_tool(&dir, name).is_err(), "{name}");
        }
        assert!(!dir.join("policy.toml").exists());
    }

    #[test]
    fn the_interface_offers_the_same_tools() {
        let names = |source: &str, after: &str| -> Vec<String> {
            let list = source.split_once(after).unwrap().1;
            let list = list.split_once(']').unwrap().0;
            list.split('"')
                .skip(1)
                .step_by(2)
                .map(str::to_owned)
                .collect()
        };
        let sorted = |mut list: Vec<String>| {
            list.sort();
            list
        };
        let all = sorted(TOOLS.iter().map(|t| (*t).to_owned()).collect());
        let editor = include_str!("../../ui/src/routes/bots/form.ts");
        assert_eq!(sorted(names(editor, "export const TOOLS = [")), all);
        // The bots made at the first start.
        let init = include_str!("init.rs");
        assert_eq!(names(init, "\ntools = ["), ["all"]);
    }

    #[test]
    fn all_and_none_stand_alone() {
        let list = |tools: &[&str]| tool_list(tools.iter().map(|t| (*t).to_owned()).collect());
        assert_eq!(list(&["all"]).unwrap(), TOOLS);
        assert!(list(&["none"]).unwrap().is_empty());
        assert!(list(&["all", "read"]).is_err());
        assert!(list(&["-shell"]).is_err());
    }
}
