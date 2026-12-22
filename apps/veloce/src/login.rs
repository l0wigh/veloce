//! `veloce login`: runs the provider's own sign-in; veloce never sees a token.

use std::path::PathBuf;
use std::process::Command;

use anyhow::{Context as _, Result, bail};
use veloce_core::config::{self, Config, ProviderKind};
use veloce_i18n::t;
use veloce_proto::{ProviderState, ProviderStatus};
use veloce_providers::{CLAUDE_HIDDEN_ENV, ClaudeError, VIBE_HIDDEN_ENV};

use crate::install::Program;
use crate::out::{self, Style, Tone};
use crate::providers;

/// Signs `claude` in with its own command, attached to the terminal, then shows
/// the state of the sign-in.
pub fn claude() -> Result<()> {
    let command = configured_command();
    run(&command, &["auth", "login"])?;
    run(&command, &["auth", "status", "--text"])
}

/// Signs in to Mistral Vibe with its own `vibe --setup`, attached to the
/// terminal, in the home of veloce (`VIBE_HOME`) and with the device flow (no
/// browser on the server). It only writes a history there, and asks nothing of
/// the model. Then shows the state of the sign-in.
pub fn vibe() -> Result<()> {
    let program = vibe_program()?;
    let home = veloce_providers::vibe_home();
    // The same settings as the provider: nothing that costs a call.
    veloce_providers::vibe_prepare_home(&home)?;
    let mut command = Command::new(&program);
    command
        .arg("--setup")
        .env("VIBE_HOME", &home)
        .env("VIBE_CLI_OIDC_FLOW", "device");
    for name in VIBE_HIDDEN_ENV {
        command.env_remove(name);
    }
    let status = command.status().map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => {
            anyhow::anyhow!(t!("login.vibe_missing", command = program.display()))
        }
        _ => e.into(),
    })?;
    if !status.success() {
        let command = format!("{} --setup", program.display());
        bail!(t!("login.failed", command = command, status = status));
    }
    let global = config::global_dir().context(t!("app.no_home"))?;
    let config = Config::load(&global, None)?;
    let all = crate::block_on(async { Ok(providers::statuses(&config, &global, None).await) })?;
    let ours: Vec<_> = all
        .into_iter()
        .filter(|p| p.kind == "mistral-vibe")
        .collect();
    print!("{}", render(&ours, Style::detect()));
    Ok(())
}

/// `vibe`: next to the `vibe-acp` of the config if that one is a path, else in
/// the `PATH`, else in `~/.local/bin`.
fn vibe_program() -> Result<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let configured = config::global_dir()
        .and_then(|global| Config::load(&global, None).ok())
        .and_then(|config| {
            config
                .providers
                .into_values()
                .filter(|p| p.kind == ProviderKind::MistralVibe)
                .find_map(|p| p.command)
        });
    let beside = configured
        .as_deref()
        .map(PathBuf::from)
        .filter(|c| c.components().count() > 1)
        .and_then(|c| c.parent().map(|dir| dir.join("vibe")));
    let local = std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(|h| PathBuf::from(h).join(".local/bin/vibe"));
    beside
        .into_iter()
        .chain(local)
        .filter_map(|file| providers::find_program(file.to_str()?, &path))
        .next()
        .or_else(|| providers::find_program("vibe", &path))
        .ok_or_else(|| anyhow::anyhow!(t!("login.vibe_missing", command = "vibe")))
}

/// The program that a kind of provider needs.
fn program_of(kind: &str) -> Program {
    if kind == "mistral-vibe" {
        Program::Vibe
    } else {
        Program::Claude
    }
}

/// `veloce login` alone: where each provider stands, in plain text.
pub fn status() -> Result<()> {
    let global = config::global_dir().context(t!("app.no_home"))?;
    let config = Config::load(&global, None)?;
    let all = crate::block_on(async { Ok(providers::statuses(&config, &global, None).await) })?;
    print!("{}", render(&all, Style::detect()));
    Ok(())
}

/// The text of `veloce login`: one block per provider, with what to do next.
fn render(all: &[ProviderStatus], style: Style) -> String {
    use std::fmt::Write as _;

    if all.is_empty() {
        return format!("{}\n", t!("providers_status.none"));
    }
    // The first line of each block, aligned; the details come under it.
    let rows: Vec<Vec<String>> = all
        .iter()
        .map(|p| {
            let (tone, state) = match p.state {
                ProviderState::Connected => (Tone::Ok, t!("providers_status.connected")),
                ProviderState::NotConnected => (Tone::Warn, t!("providers_status.not_connected")),
                ProviderState::ProgramMissing => {
                    (Tone::Fail, t!("providers_status.program_missing"))
                }
                ProviderState::Broken => (
                    Tone::Fail,
                    t!(
                        "providers_status.broken",
                        detail = p.detail.as_deref().unwrap_or("?")
                    ),
                ),
            };
            vec![
                format!("  {}", style.symbol(tone)),
                style.bold(&p.name),
                style.dim(&format!("({})", p.kind)),
                state,
            ]
        })
        .collect();
    let table = out::table(&rows);
    let mut out = format!("{}\n", t!("providers_status.title"));
    for (p, first) in all.iter().zip(table.lines()) {
        let _ = writeln!(out, "{first}");
        if let (Some(program), Some(version)) = (&p.program, &p.version) {
            let _ = writeln!(
                out,
                "{}",
                t!(
                    "providers_status.version",
                    program = program,
                    version = version
                )
            );
        }
        if !p.bots.is_empty() {
            let _ = writeln!(
                out,
                "{}",
                t!("providers_status.used_by", bots = p.bots.join(", "))
            );
        }
        match (p.state, p.program.is_some(), &p.key_env) {
            (ProviderState::ProgramMissing, ..) => {
                let install = program_of(&p.kind).install_name();
                let _ = writeln!(
                    out,
                    "{}",
                    t!("providers_status.hint_install", install = install)
                );
            }
            (ProviderState::NotConnected, true, _) => {
                let login = program_of(&p.kind).login_name();
                let _ = writeln!(out, "{}", t!("providers_status.hint_login", login = login));
            }
            (ProviderState::NotConnected, false, Some(var)) => {
                let _ = writeln!(
                    out,
                    "{}",
                    t!("providers_status.hint_key", var = var, name = p.name)
                );
            }
            _ => {}
        }
    }
    out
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
