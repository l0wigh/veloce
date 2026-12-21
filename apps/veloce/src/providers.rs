//! What state each provider is in. One source for `veloce doctor`,
//! `veloce login` and the `providers.status` method: the checks live here only.
//!
//! Nothing here keeps or returns an account, an e-mail address or a key:
//! `claude auth status` names the account, only its `loggedIn` field is read.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde_json::Value;
use veloce_core::config::ProviderKind;
use veloce_core::{Config, ConfigError};
use veloce_proto::{ProviderState, ProviderStatus};
use veloce_providers::CLAUDE_HIDDEN_ENV;

use crate::setup::kind_name;

const CLAUDE_TIMEOUT: Duration = Duration::from_secs(20);
const VERSION_TIMEOUT: Duration = Duration::from_secs(10);

/// The program as the shell would find it: `name` itself if it is a path.
pub fn find_program(name: &str, path: &OsStr) -> Option<PathBuf> {
    let executable = |file: &Path| {
        let Ok(meta) = file.metadata() else {
            return false;
        };
        #[cfg(unix)]
        let runs = std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o111 != 0;
        #[cfg(not(unix))]
        let runs = true;
        meta.is_file() && runs
    };
    if name.contains(std::path::MAIN_SEPARATOR) {
        return Some(PathBuf::from(name)).filter(|p| executable(p));
    }
    std::env::split_paths(path)
        .map(|dir| dir.join(name))
        .find(|p| executable(p))
}

/// What the check of one provider found.
pub enum Check {
    /// Nothing more to be done: the key variable is set, or none is needed.
    Ready {
        key_env: Option<String>,
    },
    /// The declaration is refused (unknown, no URL, key missing…).
    Refused(ConfigError),
    /// `claude-code`: the program was not found.
    ProgramMissing {
        command: String,
    },
    /// `claude-code`: the program did not run.
    Failed {
        command: String,
        error: String,
    },
    Timeout {
        command: String,
    },
    /// `claude-code`: the program runs, not signed in.
    SignedOut,
    /// `claude-code`: signed in.
    SignedIn {
        command: String,
    },
}

/// The check of one provider, and what is known of its program.
pub struct Probe {
    pub check: Check,
    /// `claude-code`: the command, and its version if it answered.
    pub program: Option<(String, Option<String>)>,
    pub kind: String,
    pub key_env: Option<String>,
}

/// Checks one provider of the config. Runs `claude` for `claude-code`.
pub async fn probe(config: &Config, global: &Path, name: &str) -> Probe {
    let provider = config.providers.get(name);
    let kind = provider.map_or_else(String::new, |p| kind_name(p.kind).to_owned());
    let key_env = provider.and_then(|p| p.api_key_env.clone());
    let done = |check, program| Probe {
        check,
        program,
        kind: kind.clone(),
        key_env: key_env.clone(),
    };
    // Building it checks the declaration, the URL and the key variable.
    if let Err(e) = config.provider(name) {
        return done(Check::Refused(e), None);
    }
    let Some(provider) = provider else {
        let unknown = ConfigError::UnknownProvider(name.to_owned());
        return done(Check::Refused(unknown), None);
    };
    if provider.kind != ProviderKind::ClaudeCode {
        let key_env = provider.api_key_env.clone();
        return done(Check::Ready { key_env }, None);
    }
    let command = provider.command.clone().unwrap_or_else(|| "claude".into());
    let path = std::env::var_os("PATH").unwrap_or_default();
    let Some(program) = find_program(&command, &path) else {
        let missing = Check::ProgramMissing {
            command: command.clone(),
        };
        return done(missing, Some((command, None)));
    };
    let version = version(&program).await;
    let check = claude_status(&program, global).await;
    done(check, Some((command, version)))
}

/// `<program> --version`: the first line, if it answers.
pub async fn version(program: &Path) -> Option<String> {
    let mut run = tokio::process::Command::new(program);
    for name in CLAUDE_HIDDEN_ENV {
        run.env_remove(name);
    }
    let run = run
        .arg("--version")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .output();
    let output = tokio::time::timeout(VERSION_TIMEOUT, run)
        .await
        .ok()?
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let line = text.lines().next()?.trim();
    (!line.is_empty()).then(|| line.chars().take(100).collect())
}

/// `<command> auth status`. Its output names the account: it is never kept.
pub(crate) async fn claude_status(program: &Path, dir: &Path) -> Check {
    let command = program.display().to_string();
    let mut run = tokio::process::Command::new(program);
    // The same environment as the provider: an API key would answer for the
    // subscription.
    for name in CLAUDE_HIDDEN_ENV {
        run.env_remove(name);
    }
    let run = run
        .args(["auth", "status"])
        .current_dir(dir)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .output();
    let output = match tokio::time::timeout(CLAUDE_TIMEOUT, run).await {
        Ok(Ok(output)) => output,
        Ok(Err(e)) => {
            let error = e.to_string();
            return Check::Failed { command, error };
        }
        Err(_) => return Check::Timeout { command },
    };
    let reported = serde_json::from_slice::<Value>(&output.stdout)
        .ok()
        .and_then(|v| v.get("loggedIn")?.as_bool());
    // Without that field, the exit status is all there is.
    if output.status.success() && reported != Some(false) {
        Check::SignedIn { command }
    } else {
        Check::SignedOut
    }
}

/// The state of every provider of the config, with the bots that use it.
/// `installing`: an installation of `claude` is running.
pub async fn statuses(config: &Config, global: &Path, installing: bool) -> Vec<ProviderStatus> {
    let mut users: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for bot in config.bots.values() {
        users
            .entry(bot.provider.as_str())
            .or_default()
            .push(bot.name.clone());
    }
    let mut all = Vec::new();
    for (name, provider) in &config.providers {
        // The mock one is only for trials.
        if provider.kind == ProviderKind::Mock {
            continue;
        }
        let probe = probe(config, global, name).await;
        let bots = users.remove(name.as_str()).unwrap_or_default();
        let mut status = status_of(name, &probe, bots);
        status.installing = installing && provider.kind == ProviderKind::ClaudeCode;
        all.push(status);
    }
    all
}

fn status_of(name: &str, probe: &Probe, bots: Vec<String>) -> ProviderStatus {
    let (state, detail) = match &probe.check {
        Check::Ready { .. } | Check::SignedIn { .. } => (ProviderState::Connected, None),
        Check::SignedOut => (ProviderState::NotConnected, None),
        Check::Refused(ConfigError::MissingKey(_) | ConfigError::MissingKeyName(_)) => {
            (ProviderState::NotConnected, None)
        }
        Check::Refused(e) => (ProviderState::Broken, Some(e.to_string())),
        Check::ProgramMissing { .. } => (ProviderState::ProgramMissing, None),
        Check::Failed { error, .. } => (ProviderState::Broken, Some(error.clone())),
        Check::Timeout { .. } => (ProviderState::Broken, Some("timeout".into())),
    };
    let installed = probe
        .program
        .as_ref()
        .map(|_| !matches!(probe.check, Check::ProgramMissing { .. }));
    ProviderStatus {
        name: name.to_owned(),
        kind: probe.kind.clone(),
        state,
        program: probe.program.as_ref().map(|(command, _)| command.clone()),
        installed,
        version: probe.program.as_ref().and_then(|(_, v)| v.clone()),
        key_env: probe.key_env.clone(),
        installing: false,
        detail,
        bots,
    }
}

#[cfg(test)]
#[path = "providers_tests.rs"]
mod tests;
