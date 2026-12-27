//! The update of the server, from the interfaces: one state for all of them.
//! It never cuts a bot at work: new turns are refused only while the binary is
//! being replaced, once nothing is running.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use futures::future::BoxFuture;
use serde_json::json;
use tokio::sync::broadcast::{self, error::RecvError};
use tokio::task::{AbortHandle, spawn_blocking};
use tokio::time::Instant;
use veloce_core::config::UpdateConfig;
use veloce_core::hub::Hub;
use veloce_i18n::t;
use veloce_proto::{Activity, ConversationState, UpdateHow, UpdatePhase, UpdateStatus};

use super::Notice;
use super::rpc::{Client, Outcome, Params, reply, unknown};
use crate::apply::{self, Failure, Job};
use crate::{service, update};

const FIRST_CHECK: Duration = Duration::from_secs(10);
const CHECK_EVERY: Duration = Duration::from_secs(3600);
/// The release source is asked this often at most, unless someone insists.
const CHECK_AT_MOST: Duration = Duration::from_secs(600);
/// Seconds after which the helper, which lives less, cannot act anymore.
const GIVE_UP: u64 = apply::HELPER_LIFETIME + 60;

/// Implemented methods of this module, announced by `server.hello`.
pub const METHODS: &[&str] = &[
    "update.status",
    "update.check",
    "update.install",
    "update.cancel",
];

/// A downloaded and verified version.
pub struct Release {
    pub version: String,
    pub binary: Vec<u8>,
}

/// Everything the update does outside this process: faked in the tests.
pub trait System: Send + Sync + 'static {
    /// Version of the release, if newer; `None` too without a source.
    fn check(&self) -> BoxFuture<'_, Result<Option<String>>>;
    fn download(&self) -> BoxFuture<'_, Result<Option<Release>>>;
    /// Blocking.
    fn how(&self) -> UpdateHow;
    /// Starts the replacement and the restart; nothing is changed after an
    /// error. Blocking.
    fn launch(&self, release: &Release) -> Result<()>;
    /// What the helper reported, once.
    fn report(&self) -> Option<Failure>;
    /// The helper is gone without having restarted anything. Blocking.
    fn restore(&self) -> Result<()>;
}

#[derive(Default)]
struct State {
    status: UpdateStatus,
    /// Of the installation: a cancelled one no longer changes anything.
    attempt: u64,
    task: Option<AbortHandle>,
    /// When the release source was last asked, successfully or being asked.
    checked: Option<Instant>,
}

impl State {
    fn busy(&self) -> bool {
        use UpdatePhase::{Installing, Restarting, Waiting};
        matches!(self.status.state, Waiting | Installing | Restarting)
    }
}

/// How often a check may reach the release source.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Limit {
    None,
    /// At most once in `CHECK_AT_MOST`.
    Soon,
}

pub struct Updates {
    /// `None`: updates are never looked for.
    system: Option<Arc<dyn System>>,
    state: Mutex<State>,
    notices: broadcast::Sender<Notice>,
}

impl Updates {
    pub fn new(system: Option<Arc<dyn System>>, notices: broadcast::Sender<Notice>) -> Arc<Self> {
        let mut state = State::default();
        state.status.current = env!("CARGO_PKG_VERSION").to_owned();
        Arc::new(Self {
            system,
            state: Mutex::new(state),
            notices,
        })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn status(&self) -> UpdateStatus {
        self.lock().status.clone()
    }

    /// Changes the state, telling the interfaces if the status is another one.
    /// The lock is held meanwhile, so that changes arrive in order.
    fn change<T>(&self, change: impl FnOnce(&mut State) -> T) -> T {
        let mut state = self.lock();
        let before = state.status.clone();
        let done = change(&mut state);
        if state.status != before {
            // Nobody listening is not an error.
            let _ = self.notices.send(Notice::Update(state.status.clone()));
        }
        done
    }

    /// Changes the status of an installation; `false` if it was cancelled.
    fn step(&self, attempt: u64, change: impl FnOnce(&mut UpdateStatus)) -> bool {
        self.change(|s| {
            let current = s.attempt == attempt;
            if current {
                change(&mut s.status);
            }
            current
        })
    }

    async fn how(system: &Arc<dyn System>) -> UpdateHow {
        let system = system.clone();
        spawn_blocking(move || system.how())
            .await
            .unwrap_or_default()
    }

    /// Tells what the last update reported, then looks for new versions.
    pub fn start(self: &Arc<Self>) {
        let Some(system) = self.system.clone() else {
            return;
        };
        if let Some(failure) = system.report() {
            let how = system.how();
            self.change(|s| {
                s.status.state = UpdatePhase::Failed;
                s.status.offered = Some(failure.version);
                s.status.error = Some(failure.error);
                s.status.how = how;
            });
        }
        let updates = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(FIRST_CHECK).await;
            loop {
                // Without a network, there is nothing to say.
                // Not limited: the hourly look is the one that must not be
                // skipped. It still counts for the limit of the others.
                let _ = updates.check(false, Limit::None).await;
                tokio::time::sleep(CHECK_EVERY).await;
            }
        });
    }

    /// `asked` by someone: a failure shown is then forgotten. With `Limit::Soon`,
    /// the source is not asked again if it was a short while ago: the known
    /// status is given.
    pub async fn check(&self, asked: bool, limit: Limit) -> Result<UpdateStatus> {
        let Some(system) = self.system.clone() else {
            return Ok(self.status());
        };
        // The time is taken before asking, so that two windows opening together
        // ask once; an error gives it back, to try again at once.
        let before = {
            let mut state = self.lock();
            let before = state.checked;
            if limit == Limit::Soon && before.is_some_and(|at| at.elapsed() < CHECK_AT_MOST) {
                return Ok(state.status.clone());
            }
            state.checked = Some(Instant::now());
            before
        };
        let found = match system.check().await {
            Ok(found) => found,
            Err(e) => {
                self.lock().checked = before;
                return Err(e);
            }
        };
        let how = match found {
            Some(_) => Self::how(&system).await,
            None => UpdateHow::default(),
        };
        self.change(|s| {
            if s.busy() {
                return;
            }
            let failed = s.status.state == UpdatePhase::Failed && !asked;
            if let Some(version) = found {
                s.status.offered = Some(version);
                s.status.how = how;
                if !failed {
                    s.status.state = UpdatePhase::Available;
                    s.status.error = None;
                }
            } else if !failed {
                s.status.state = UpdatePhase::Idle;
                (s.status.offered, s.status.error) = (None, None);
            }
        });
        Ok(self.status())
    }

    /// `now` is refused while a bot works: the conversations concerned are then
    /// given, and nothing is done. An installation under way is left as it is.
    pub async fn install(
        self: &Arc<Self>,
        hub: Arc<Hub>,
        now: bool,
    ) -> Result<(UpdateStatus, Vec<Activity>)> {
        if self.lock().busy() {
            return Ok((self.status(), Vec::new()));
        }
        let system = self.system.clone().context(t!("app.update.manual"))?;
        if Self::how(&system).await != UpdateHow::Service {
            bail!(t!("app.update.manual"));
        }
        if now {
            let mut busy = hub.activity();
            busy.retain(|a| a.state != ConversationState::Idle);
            if !busy.is_empty() {
                return Ok((self.status(), busy));
            }
        }
        self.change(|s| {
            // Another window may have asked meanwhile.
            if s.busy() {
                return Ok(());
            }
            if !matches!(s.status.state, UpdatePhase::Available | UpdatePhase::Failed) {
                bail!(t!("app.update.nothing"));
            }
            s.status.state = if now {
                UpdatePhase::Installing
            } else {
                UpdatePhase::Waiting
            };
            s.status.how = UpdateHow::Service;
            s.status.error = None;
            s.attempt += 1;
            let (updates, attempt) = (self.clone(), s.attempt);
            let task = tokio::spawn(async move {
                if let Err(e) = updates.apply(hub, system, attempt).await {
                    updates.step(attempt, |status| {
                        status.state = UpdatePhase::Failed;
                        status.error = Some(format!("{e:#}"));
                    });
                }
            });
            s.task = Some(task.abort_handle());
            Ok(())
        })?;
        Ok((self.status(), Vec::new()))
    }

    /// Only a wait can be cancelled: once the binary is being replaced, it goes
    /// to its end.
    pub fn cancel(&self) -> UpdateStatus {
        self.change(|s| {
            if s.status.state == UpdatePhase::Waiting {
                s.attempt += 1;
                s.status.state = UpdatePhase::Available;
                if let Some(task) = s.task.take() {
                    task.abort();
                }
            }
        });
        self.status()
    }

    async fn apply(&self, hub: Arc<Hub>, system: Arc<dyn System>, attempt: u64) -> Result<()> {
        let Some(release) = system.download().await? else {
            self.step(attempt, |s| {
                s.state = UpdatePhase::Idle;
                s.offered = None;
            });
            return Ok(());
        };
        if !self.step(attempt, |s| s.offered = Some(release.version.clone())) {
            return Ok(());
        }
        // Listening before looking: no change falls in between.
        let mut changes = hub.watch();
        let _closed = loop {
            if let Ok(closed) = hub.close() {
                break closed;
            }
            if !self.step(attempt, |s| s.state = UpdatePhase::Waiting) {
                return Ok(());
            }
            // Changes lost are no matter: everything is looked at again.
            if let Err(RecvError::Closed) = changes.recv().await {
                bail!(t!("core.hub.conversation_stopped"));
            }
        };
        // From here on, nothing can cancel.
        if !self.step(attempt, |s| s.state = UpdatePhase::Installing) {
            return Ok(());
        }
        let launching = system.clone();
        spawn_blocking(move || launching.launch(&release))
            .await?
            .map_err(|e| {
                anyhow::anyhow!(t!("app.update.helper_failed", error = format!("{e:#}")))
            })?;
        self.step(attempt, |s| s.state = UpdatePhase::Restarting);
        // The restart ends this process. What follows is for when it does not.
        for _ in 0..GIVE_UP {
            tokio::time::sleep(Duration::from_secs(1)).await;
            if let Some(failure) = system.report() {
                bail!(failure.error);
            }
        }
        spawn_blocking(move || system.restore()).await??;
        bail!(t!("app.update.timed_out"))
    }
}

pub async fn call(client: &mut Client, method: &str, p: Params<'_>) -> Outcome {
    let updates = client.server.updates.clone();
    match method {
        "update.status" => reply(updates.status()),
        // `quiet` (the interface loading): limited, and a failure shown stays.
        // Else someone asked: the source is asked now and the failure forgotten.
        "update.check" => {
            let quiet = match &p.0["quiet"] {
                serde_json::Value::Null => false,
                v => v.as_bool().context("`quiet`: boolean")?,
            };
            if quiet {
                // The interface is loading, and its next requests wait for this
                // one: what is known now, then an `update` if there is news.
                let known = updates.status();
                tokio::spawn(async move { updates.check(false, Limit::Soon).await });
                return reply(known);
            }
            reply(updates.check(true, Limit::None).await?)
        }
        "update.install" => {
            let now = match p.text("when")? {
                "now" => true,
                "idle" => false,
                _ => return Err(anyhow::anyhow!("`when`: \"now\" or \"idle\"").into()),
            };
            let (status, busy) = updates.install(client.server.hub.clone(), now).await?;
            reply(json!({"status": status, "busy": busy}))
        }
        "update.cancel" => reply(updates.cancel()),
        _ => unknown(method),
    }
}

/// The installed service and its release source.
pub struct Installed {
    hub: Arc<Hub>,
    listen: SocketAddr,
}

impl Installed {
    pub fn new(hub: Arc<Hub>, listen: SocketAddr) -> Self {
        Self { hub, listen }
    }

    /// Read at each use: the global config may change.
    fn source(&self) -> Result<Option<UpdateConfig>> {
        Ok(self.hub.team().config()?.update)
    }

    fn report_path(&self) -> std::path::PathBuf {
        self.hub.team().global.join("update-failed.json")
    }
}

impl System for Installed {
    fn check(&self) -> BoxFuture<'_, Result<Option<String>>> {
        Box::pin(async move {
            match self.source()? {
                Some(source) => update::newer_available(&source, env!("CARGO_PKG_VERSION")).await,
                None => Ok(None),
            }
        })
    }

    fn download(&self) -> BoxFuture<'_, Result<Option<Release>>> {
        Box::pin(async move {
            let source = self.source()?.context(t!("app.update.no_source"))?;
            let found = update::fetch(&source, env!("CARGO_PKG_VERSION")).await?;
            Ok(found.map(|(version, binary)| Release { version, binary }))
        })
    }

    /// The installed service runs this binary, and is this very process.
    fn how(&self) -> UpdateHow {
        let ours = service::state() == service::State::Running
            && service::is_ours().unwrap_or(false)
            && service::main_pid() == Some(std::process::id());
        if ours {
            UpdateHow::Service
        } else {
            UpdateHow::Manual
        }
    }

    fn launch(&self, release: &Release) -> Result<()> {
        let job = Job {
            target: veloce_providers::this_program()?,
            listen: self.listen,
            version: release.version.clone(),
            previous: env!("CARGO_PKG_VERSION").to_owned(),
            report: self.report_path(),
        };
        apply::launch(&job, &release.binary, apply::systemd_run)
    }

    fn report(&self) -> Option<Failure> {
        apply::take_report(&self.report_path())
    }

    fn restore(&self) -> Result<()> {
        apply::restore(&veloce_providers::this_program()?)
    }
}

#[cfg(test)]
#[path = "updates_tests.rs"]
mod tests;
