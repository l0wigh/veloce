//! What state each provider is in. One source for `veloce doctor`,
//! `veloce login` and the `providers.status` method: the checks live here only.
//!
//! Nothing here keeps or returns an account, an e-mail address or a key:
//! `claude auth status` names the account, only its `loggedIn` field is read.

use std::collections::{BTreeMap, HashMap};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde_json::Value;
use tokio::sync::watch;
use veloce_core::config::{ProviderConfig, ProviderKind};
use veloce_core::{Config, ConfigError};
use veloce_proto::{Allowance, ProviderState, ProviderStatus};
use veloce_providers::{CLAUDE_HIDDEN_ENV, MistralVibe, VIBE_HIDDEN_ENV};

use crate::install::Program;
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
    /// `claude-code`, `mistral-vibe`: the program was not found.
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

/// Checks one provider of the config. Runs `claude` for `claude-code`, and only
/// looks at the files of `VIBE_HOME` for `mistral-vibe`.
pub async fn probe(config: &Config, global: &Path, name: &str) -> Probe {
    probe_in(config, global, name, &veloce_providers::vibe_home()).await
}

/// [`probe`] with the `VIBE_HOME` to look in.
pub async fn probe_in(config: &Config, global: &Path, name: &str, vibe_home: &Path) -> Probe {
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
    let Some(program_kind) = Program::of_kind(provider.kind) else {
        let key_env = provider.api_key_env.clone();
        return done(Check::Ready { key_env }, None);
    };
    let default = match program_kind {
        Program::Claude => "claude",
        Program::Vibe => "vibe-acp",
    };
    let command = provider
        .command
        .clone()
        .unwrap_or_else(|| default.to_owned());
    let path = std::env::var_os("PATH").unwrap_or_default();
    let Some(program) = find_program(&command, &path) else {
        let missing = Check::ProgramMissing {
            command: command.clone(),
        };
        return done(missing, Some((command, None)));
    };
    let version = version(&program).await;
    if program_kind == Program::Vibe {
        let check = if signed_in(vibe_home) {
            Check::SignedIn {
                command: command.clone(),
            }
        } else {
            Check::SignedOut
        };
        return done(check, Some((command, version)));
    }
    let check = claude_status(&program, global).await;
    done(check, Some((command, version)))
}

/// Whether Vibe has signed in: its token file is there and not empty. Only the
/// existence and the size are looked at, never the content.
fn signed_in(vibe_home: &Path) -> bool {
    std::fs::metadata(vibe_home.join("oidc_tokens.json")).is_ok_and(|m| m.is_file() && m.len() > 0)
}

/// How often the allowance of a Vibe subscription is read, at most.
const ALLOWANCE_EVERY: Duration = Duration::from_secs(10 * 60);

/// What was last read of the allowance of each `mistral-vibe` provider, and
/// the reading under way. A reading starts a `vibe-acp` (about 5 s): it is
/// made on a task of its own, shared by `providers.status`, which only returns
/// what is there (nothing the first time, the value at the next call after it
/// ends), and by the quotas, which wait for it off the request.
pub struct Allowances {
    /// The `VIBE_HOME` of the providers.
    pub home: PathBuf,
    every: Duration,
    slots: Mutex<HashMap<String, Slot>>,
}

#[derive(Default)]
struct Slot {
    value: Option<Allowance>,
    read_at: Option<Instant>,
    /// Closed when the reading under way ends.
    running: Option<watch::Receiver<()>>,
    /// The last successful reading, until the quotas take it.
    fresh: Option<Allowance>,
}

impl Default for Allowances {
    fn default() -> Self {
        Self::new(veloce_providers::vibe_home(), ALLOWANCE_EVERY)
    }
}

impl Allowances {
    pub fn new(home: PathBuf, every: Duration) -> Self {
        Self {
            home,
            every,
            slots: Mutex::default(),
        }
    }

    /// The `vibe-acp` that reads the allowance of `provider`.
    fn reader(&self, provider: &ProviderConfig, global: &Path) -> MistralVibe {
        let command = provider.command.as_deref().unwrap_or("vibe-acp");
        MistralVibe::new(command, global.join("mistral-vibe")).with_home(self.home.clone())
    }

    fn slots(&self) -> MutexGuard<'_, HashMap<String, Slot>> {
        self.slots.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The last reading of `name`, and the one under way. Starts one in the
    /// background if the last is older than the delay and none is running.
    fn read(
        self: &Arc<Self>,
        name: &str,
        vibe: MistralVibe,
    ) -> (Option<Allowance>, Option<watch::Receiver<()>>) {
        let mut slots = self.slots();
        let slot = slots.entry(name.to_owned()).or_default();
        let old = slot.read_at.is_none_or(|at| at.elapsed() >= self.every);
        if old && slot.running.is_none() {
            let (done, running) = watch::channel(());
            slot.running = Some(running);
            let (cache, name) = (self.clone(), name.to_owned());
            tokio::spawn(async move {
                let reading = vibe.allowance().await;
                let mut slots = cache.slots();
                let slot = slots.entry(name).or_default();
                slot.running = None;
                // A failure is tried again after the delay, like a success; the
                // old value stays meanwhile.
                slot.read_at = Some(Instant::now());
                // Only this attempt may give quotas a new reading: an older
                // value not taken yet must not be dated as new after a failure.
                slot.fresh = None;
                if let Ok(value) = reading {
                    slot.fresh = value.clone();
                    slot.value = value;
                }
                drop(slots);
                drop(done);
            });
        }
        (slot.value.clone(), slot.running.clone())
    }

    /// Waits for the reading that is due or under way, then gives the last
    /// successful one if the quotas have not taken it yet: each reading is
    /// given once, so an old value is never dated as new. Only for a connected
    /// `provider`: without a sign-in, nothing is started.
    pub(crate) async fn take(
        self: &Arc<Self>,
        name: &str,
        provider: &ProviderConfig,
        global: &Path,
    ) -> Option<Allowance> {
        if !signed_in(&self.home) {
            return None;
        }
        let (_, running) = self.read(name, self.reader(provider, global));
        if let Some(mut running) = running {
            // Nothing is ever sent: this ends when the reading does.
            let _ = running.changed().await;
        }
        self.slots().get_mut(name)?.fresh.take()
    }
}

/// `<program> --version`: the first line, if it answers.
pub async fn version(program: &Path) -> Option<String> {
    let mut run = tokio::process::Command::new(program);
    for name in CLAUDE_HIDDEN_ENV.into_iter().chain(VIBE_HIDDEN_ENV) {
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
/// `installing`: the program whose installation is running. Without the
/// allowance of Vibe (it needs a running server to keep it).
pub async fn statuses(
    config: &Config,
    global: &Path,
    installing: Option<Program>,
) -> Vec<ProviderStatus> {
    let home = veloce_providers::vibe_home();
    statuses_with(config, global, installing, &home, None).await
}

/// [`statuses`] with the `VIBE_HOME`, and the cache that gives the allowance
/// of the Vibe providers that are connected.
pub async fn statuses_with(
    config: &Config,
    global: &Path,
    installing: Option<Program>,
    vibe_home: &Path,
    allowances: Option<&Arc<Allowances>>,
) -> Vec<ProviderStatus> {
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
        let probe = probe_in(config, global, name, vibe_home).await;
        let bots = users.remove(name.as_str()).unwrap_or_default();
        let mut status = status_of(name, &probe, bots);
        status.sign_in = can_sign_in(config, provider.kind);
        status.installing = installing.is_some() && installing == Program::of_kind(provider.kind);
        if provider.kind == ProviderKind::MistralVibe
            && status.state == ProviderState::Connected
            && let Some(cache) = allowances
        {
            let vibe = cache
                .reader(provider, global)
                .with_home(vibe_home.to_owned());
            status.allowance = cache.read(name, vibe).0;
        }
        all.push(status);
    }
    all
}

/// Whether the interface may sign in to this kind of provider (`signin.start`).
pub fn can_sign_in(config: &Config, kind: ProviderKind) -> bool {
    match Program::of_kind(kind) {
        Some(Program::Claude) => config.web.claude_sign_in.unwrap_or(true),
        Some(Program::Vibe) => true,
        None => false,
    }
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
        sign_in: false,
        detail,
        bots,
        allowance: None,
    }
}

#[cfg(test)]
#[path = "providers_tests.rs"]
pub(crate) mod tests;
