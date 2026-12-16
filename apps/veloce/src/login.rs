//! `veloce login`: runs the provider's own sign-in; veloce never sees a token.

use std::process::Command;

use anyhow::{Result, bail};
use veloce_core::config::{self, Config, ProviderKind};
use veloce_i18n::t;
use veloce_providers::{CLAUDE_HIDDEN_ENV, ClaudeError};

/// Signs `claude` in with its own command, attached to the terminal, then shows
/// the state of the sign-in.
pub fn claude() -> Result<()> {
    let command = configured_command();
    run(&command, &["auth", "login"])?;
    run(&command, &["auth", "status", "--text"])
}

/// The `command` of the `claude-code` provider of the global config, if any.
fn configured_command() -> String {
    config::global_dir()
        .and_then(|global| Config::load(&global, None).ok())
        .and_then(|config| {
            config
                .providers
                .into_values()
                .filter(|p| p.kind == ProviderKind::ClaudeCode)
                .find_map(|p| p.command)
        })
        .unwrap_or_else(|| "claude".into())
}

fn run(program: &str, args: &[&str]) -> Result<()> {
    let mut command = Command::new(program);
    command.args(args);
    for name in CLAUDE_HIDDEN_ENV {
        command.env_remove(name);
    }
    let status = match command.status() {
        Ok(status) => status,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(ClaudeError::Missing(program.into()).into());
        }
        Err(e) => return Err(ClaudeError::Io(e).into()),
    };
    if !status.success() {
        let command = format!("{program} {}", args.join(" "));
        bail!(t!("login.failed", command = command, status = status));
    }
    Ok(())
}
