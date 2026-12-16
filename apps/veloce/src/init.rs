use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::Path;

use anyhow::Result;
use veloce_i18n::t;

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

[providers.ollama]
kind = "openai"
base_url = "http://localhost:11434/v1"

[providers.mock]
kind = "mock"
"#,
    ),
    (
        "bots/atlas.toml",
        r#"name = "atlas"
provider = "anthropic"
model = "claude-sonnet-5-5"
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
    pub yes: bool,
}

/// Never rewrites an existing file.
pub fn run(root: &Path, _options: Options) -> Result<()> {
    for (name, content) in FILES {
        let path = root.join(name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                file.write_all(content.as_bytes())?;
                println!("{}", t!("app.init.created", path = path.display()));
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                println!("{}", t!("app.init.kept", path = path.display()));
            }
            Err(e) => return Err(e.into()),
        }
    }
    println!("\n{}", t!("app.init.next"));
    Ok(())
}
