//! `signin.*`: signs in to a subscription (Claude, Mistral Vibe) from the
//! interface. Veloce runs the official program of the provider, shows its link
//! and, for Claude, hands it the code that the human brings back.
//!
//! - Nothing comes from the client but the name of a provider and that code:
//!   the program and its arguments are fixed (`claude.rs`, `vibe.rs`).
//! - One sign-in at a time: a new one ends the one before, so that a closed
//!   page never blocks the next try.
//! - Its state is only given to who knows its random `id`: no notification.
//! - The link and the code are never written, neither to a file nor to a log.

mod claude;
mod vibe;

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use anyhow::{Result, anyhow, ensure};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use veloce_i18n::t;
use veloce_proto::{SignIn, SignInFailure, SignInStep};

use super::Server;
use super::rpc::{Client, Outcome, Params, reply, unknown};
use crate::install::Program;
use crate::providers::{self, Check};

/// Implemented methods of this module, announced by `server.hello`.
pub const METHODS: &[&str] = &["signin.start", "signin.get", "signin.code", "signin.cancel"];

/// Longest sign-in: the program is then killed.
const LIMIT: Duration = Duration::from_secs(15 * 60);
/// Longest code accepted.
const MAX_CODE: usize = 4096;

/// The sign-in under way, or the last one, kept until the next.
#[derive(Default)]
pub struct SignIns(Mutex<Option<Current>>);

struct Current {
    id: String,
    provider: String,
    step: Arc<watch::Sender<SignInStep>>,
    codes: mpsc::Sender<String>,
    task: JoinHandle<()>,
}

impl Current {
    fn seen(&self) -> SignIn {
        SignIn {
            id: self.id.clone(),
            provider: self.provider.clone(),
            step: self.step.borrow().clone(),
        }
    }
}

impl Drop for Current {
    fn drop(&mut self) {
        // Kills the program (`kill_on_drop`).
        self.task.abort();
    }
}

impl SignIns {
    fn slot(&self) -> MutexGuard<'_, Option<Current>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What a driver (`claude::run`, `vibe::run`) works with. Dropping its future
/// must stop the program it runs.
pub(super) struct Attempt {
    pub program: PathBuf,
    /// `VIBE_HOME`; of no use to `claude`.
    pub vibe_home: PathBuf,
    /// Working folder for the program, never a project.
    pub workdir: PathBuf,
    step: Arc<watch::Sender<SignInStep>>,
    /// What `signin.code` brings, already trimmed and never empty.
    pub codes: mpsc::Receiver<String>,
}

impl Attempt {
    pub fn tell(&self, step: SignInStep) {
        self.step.send_replace(step);
    }
}

/// Why a driver gave up. `detail` holds no link and no code.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Stopped {
    pub reason: SignInFailure,
    pub detail: Option<String>,
}

impl Stopped {
    pub fn new(reason: SignInFailure, detail: Option<String>) -> Self {
        Self { reason, detail }
    }
}

pub async fn call(client: &mut Client, method: &str, p: Params<'_>) -> Outcome {
    let server = client.server.clone();
    match method {
        "signin.start" => reply(start(&server, p.text("provider")?)?),
        "signin.get" => {
            let slot = server.signins.slot();
            reply(known(&slot, p.text("id")?)?.seen())
        }
        "signin.code" => {
            let (id, code) = (p.text("id")?, p.text("code")?.trim());
            ensure_code(code)?;
            let slot = server.signins.slot();
            let current = known(&slot, id)?;
            let Ok(permit) = current.codes.try_reserve() else {
                return Err(anyhow!(t!("signin.no_code_wanted")).into());
            };
            // In one go, and before the driver reads the code: an end told
            // meanwhile is never overwritten, and its next step comes after.
            let wanted = current.step.send_if_modified(|step| {
                let wanted = matches!(
                    step,
                    SignInStep::Waiting {
                        wants_code: true,
                        ..
                    }
                );
                if wanted {
                    *step = SignInStep::Checking;
                }
                wanted
            });
            if !wanted {
                return Err(anyhow!(t!("signin.no_code_wanted")).into());
            }
            permit.send(code.to_owned());
            reply(current.seen())
        }
        "signin.cancel" => {
            let id = p.text("id")?;
            let mut slot = server.signins.slot();
            // Already replaced or over: nothing left to stop.
            if slot.as_ref().is_some_and(|c| c.id == id) {
                *slot = None;
            }
            reply(())
        }
        _ => unknown(method),
    }
}

/// One line of visible characters: it is written to the input of a program.
fn ensure_code(code: &str) -> Result<()> {
    ensure!(
        !code.is_empty() && code.len() <= MAX_CODE && code.chars().all(|c| c.is_ascii_graphic()),
        t!("signin.bad_code")
    );
    Ok(())
}

fn known<'a>(slot: &'a Option<Current>, id: &str) -> Result<&'a Current> {
    slot.as_ref()
        .filter(|c| c.id == id)
        .ok_or_else(|| anyhow!(t!("signin.over")))
}

fn start(server: &Arc<Server>, name: &str) -> Result<SignIn> {
    let team = server.hub.team();
    let config = team.config()?;
    let provider = config
        .providers
        .get(name)
        .filter(|p| providers::can_sign_in(&config, p.kind))
        .ok_or_else(|| anyhow!(t!("signin.unsupported")))?;
    let kind = Program::of_kind(provider.kind).ok_or_else(|| anyhow!(t!("signin.unsupported")))?;
    let command = provider.command.clone().unwrap_or_else(|| {
        match kind {
            Program::Claude => "claude",
            Program::Vibe => "vibe-acp",
        }
        .to_owned()
    });
    let path = std::env::var_os("PATH").unwrap_or_default();
    let program = providers::find_program(&command, &path);
    let step = Arc::new(watch::Sender::new(SignInStep::Starting));
    let (codes, given) = mpsc::channel(1);
    let task = tokio::spawn(run(
        server.clone(),
        name.to_owned(),
        kind,
        program.map(|program| Attempt {
            program,
            vibe_home: server.allowances.home.clone(),
            workdir: team.global.clone(),
            step: step.clone(),
            codes: given,
        }),
        step.clone(),
    ));
    let current = Current {
        id: random_id()?,
        provider: name.to_owned(),
        step,
        codes,
        task,
    };
    let seen = current.seen();
    // The one before ends here.
    *server.signins.slot() = Some(current);
    Ok(seen)
}

async fn run(
    server: Arc<Server>,
    provider: String,
    kind: Program,
    attempt: Option<Attempt>,
    step: Arc<watch::Sender<SignInStep>>,
) {
    let ended = match attempt {
        None => Err(Stopped::new(SignInFailure::ProgramMissing, None)),
        Some(mut attempt) => {
            let driven = async {
                match kind {
                    Program::Claude => claude::run(&mut attempt).await,
                    Program::Vibe => vibe::run(&mut attempt).await,
                }
            };
            tokio::time::timeout(LIMIT, driven)
                .await
                .unwrap_or_else(|_| Err(Stopped::new(SignInFailure::Expired, None)))
        }
    };
    let ended = match ended {
        Ok(()) => {
            step.send_replace(SignInStep::Checking);
            verify(&server, &provider).await
        }
        stopped => stopped,
    };
    step.send_replace(match ended {
        Ok(()) => SignInStep::Done,
        Err(Stopped { reason, detail }) => SignInStep::Failed { reason, detail },
    });
}

/// The driver says it is done: the same check as `providers.status` has the
/// last word.
async fn verify(server: &Server, provider: &str) -> Result<(), Stopped> {
    let broken = |detail| Stopped::new(SignInFailure::Broken, detail);
    let team = server.hub.team();
    let config = team.config().map_err(|e| broken(Some(e.to_string())))?;
    let probe = providers::probe_in(&config, &team.global, provider, &server.allowances.home).await;
    match probe.check {
        Check::SignedIn { .. } => Ok(()),
        _ => Err(broken(None)),
    }
}

fn random_id() -> Result<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|e| anyhow!("{e}"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
mod tests;
