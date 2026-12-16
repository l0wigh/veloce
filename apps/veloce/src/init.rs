use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::Path;

use anyhow::{Result, bail};
use veloce_core::Config;
use veloce_core::config::built_in_providers;
use veloce_i18n::t;

/// Providers of the config template that `--provider` accepts, each with the
/// default model of `atlas`.
const PROVIDERS: &[(&str, &str)] = &[
    ("anthropic", "claude-sonnet-5-5"),
    ("openai", "gpt-6.1-sol"),
    ("openrouter", "anthropic/claude-sonnet-5.5"),
    ("opencode", "deepseek-v4.1-flash"),
    ("opencode-go", "deepseek-v4.1-flash"),
    ("ollama", "qwen3"),
    ("claude-code", "claude-sonnet-5-5"),
];

const ENV: &str = r#"# Variables read by veloce at startup, for the command line and the service.
# One KEY=value per line. A variable already set in the environment wins.
# The file is ignored if others can read or write it (chmod 600).

# ANTHROPIC_API_KEY=
# OPENAI_API_KEY=
# OPENROUTER_API_KEY=
# OPENCODE_API_KEY=
"#;

const FILES: &[(&str, &str)] = &[
    (
        "config.toml",
        r#"# API keys are read from the environment, never written here.

[providers.anthropic]
kind = "anthropic"
api_key_env = "ANTHROPIC_API_KEY"

[providers.openai]
kind = "openai"
base_url = "https://api.openai.com/v1"
api_key_env = "OPENAI_API_KEY"

[providers.openrouter]
kind = "openai"
base_url = "https://openrouter.ai/api/v1"
api_key_env = "OPENROUTER_API_KEY"

[providers.opencode]
kind = "opencode-zen"
base_url = "https://opencode.ai/inference/v1"
api_key_env = "OPENCODE_API_KEY"
session_header = "x-opencode-session"

[providers.opencode-go]
kind = "openai"
base_url = "https://opencode.ai/zen/go/v1"
api_key_env = "OPENCODE_API_KEY"
session_header = "x-opencode-session"

[providers.ollama]
kind = "openai"
base_url = "http://localhost:11434/v1"

# The installed `claude` program, with its own subscription sign-in.
[providers.claude-code]
kind = "claude-code"

[providers.mock]
kind = "mock"
"#,
    ),
    (
        "bots/atlas.toml",
        r#"name = "atlas"
{model}
persona = "atlas"
tools = ["read", "write", "edit", "glob", "grep", "shell", "http_fetch", "ask", "memory", "skills"]
can_create_bots = true
policy = "smart"
"#,
    ),
    (
        "bots/echo.toml",
        r#"# Bot without network access, to try the CLI.
name = "echo"
provider = "mock"
model = "mock"
"#,
    ),
    (
        "personas/atlas.md",
        "Direct, concise, curious. Answer in the user's language.\n",
    ),
];

pub struct Options {
    pub provider: Option<String>,
    pub model: Option<String>,
    /// Configuration only: the web assistant makes the first bot.
    pub no_bots: bool,
    /// Read by the caller: nothing is asked here.
    #[allow(dead_code)]
    pub yes: bool,
}

/// Never rewrites an existing file, and never asks anything: `yes` changes
/// nothing.
pub fn run(root: &Path, options: Options) -> Result<()> {
    let Options {
        provider,
        model,
        no_bots,
        yes: _,
    } = options;
    // Checked before anything is written.
    let name = provider.as_deref().unwrap_or("anthropic");
    let providers = Config::load(root, None)
        .map(|config| config.providers)
        .unwrap_or_else(|_| built_in_providers());
    if !providers.contains_key(name) {
        let choices: Vec<&str> = providers.keys().map(String::as_str).collect();
        bail!(t!(
            "app.init.unknown_provider",
            provider = name,
            choices = choices.join(", ")
        ));
    }
    let default_model = PROVIDERS.iter().find(|(p, _)| *p == name).map(|(_, m)| *m);
    let chosen = model
        .as_deref()
        .or(default_model)
        .unwrap_or_default()
        .trim();
    if chosen.is_empty() {
        bail!(t!("app.init.empty_model"));
    }
    // A JSON string is also a TOML string.
    let atlas = format!(
        "provider = \"{name}\"\nmodel = {}",
        serde_json::to_string(chosen)?
    );
    let asked = provider.is_some() || model.is_some();

    for (file, content) in FILES {
        if no_bots && (file.starts_with("bots/") || file.starts_with("personas/")) {
            continue;
        }
        let path = root.join(file);
        let content = content.replace("{model}", &atlas);
        let created = create(&path, &content, 0o666)?;
        if !created && asked && *file == "bots/atlas.toml" {
            eprintln!("{}", t!("app.init.not_applied", path = path.display()));
        }
    }
    create(&root.join("env"), ENV, 0o600)?;

    let next = if no_bots {
        t!("app.init.next_no_bots")
    } else {
        t!("app.init.next")
    };
    println!("\n{next}");
    Ok(())
}

/// Writes the file unless it exists, and says which. `mode` applies to a new
/// file, within the limits of the umask.
fn create(path: &Path, content: &str, mode: u32) -> Result<bool> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, mode);
    #[cfg(not(unix))]
    let _ = mode;
    match options.open(path) {
        Ok(mut file) => {
            file.write_all(content.as_bytes())?;
            println!("{}", t!("app.init.created", path = path.display()));
            Ok(true)
        }
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {
            println!("{}", t!("app.init.kept", path = path.display()));
            Ok(false)
        }
        Err(e) => Err(e.into()),
    }
}
