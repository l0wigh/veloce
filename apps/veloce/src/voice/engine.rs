//! Runs the local engines, only while they are used.
//!
//! An engine is a program that listens on a free port of the loopback. It is
//! started by the first request, shared by the next ones, started again if it
//! died or if its [`Launch`] changed, and stopped once unused for a while.

use std::ffi::OsString;
use std::net::{Ipv4Addr, TcpListener};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use anyhow::{Result, anyhow};
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::{Child, Command};
use tokio::sync::Notify;
use tokio::task::JoinHandle;
use tokio::time::Instant;
use veloce_proto::VoicePackage;

/// How long an engine stays without being used.
pub const IDLE: Duration = Duration::from_secs(5 * 60);
/// Longest start of an engine.
pub const START: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    pub program: PathBuf,
    /// `{port}` is replaced by the port, here and in the values of `env`.
    pub args: Vec<OsString>,
    /// With `PATH` and `HOME`, the only variables the program gets: the keys
    /// of Veloce are not for it.
    pub env: Vec<(OsString, OsString)>,
    /// Path of a `GET` that gets any HTTP answer once the engine is ready.
    pub ready: String,
}

/// Bytes of the stderr of an engine that are kept.
const STDERR_KEPT: usize = 4096;
/// Lines of it that an error quotes.
const STDERR_LINES: usize = 10;
/// Between two looks at an engine that starts.
const PROBE_EVERY: Duration = Duration::from_millis(50);

/// The engines of a server.
pub struct Engines {
    idle: Duration,
    /// One lock per engine: the start of one does not hold back the other.
    tinyasr: Slot,
    whisper: Slot,
    pocket: Slot,
    pocket_english: Slot,
}

type Slot = Arc<tokio::sync::Mutex<Option<Running>>>;

/// An engine that answered at least once. Dropping it kills the program.
struct Running {
    launch: Launch,
    child: Child,
    url: String,
    usage: Arc<Usage>,
    /// Stops the engine once unused.
    watcher: Option<JoinHandle<()>>,
}

impl Running {
    fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    async fn end(mut self) {
        // Fails only if the program is already gone.
        let _ = self.child.kill().await;
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if let Some(watcher) = self.watcher.take() {
            watcher.abort();
        }
    }
}

/// Who uses an engine, and since when nobody does.
struct Usage {
    /// Number of leases, and when the last one was dropped.
    state: Mutex<(usize, Instant)>,
    released: Notify,
}

impl Usage {
    fn state(&self) -> MutexGuard<'_, (usize, Instant)> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// An engine in use: it is not stopped for being unused as long as this lives.
pub struct Lease {
    /// `http://127.0.0.1:<port>`, without a final `/`.
    pub url: String,
    usage: Arc<Usage>,
}

impl Lease {
    fn new(running: &Running) -> Self {
        running.usage.state().0 += 1;
        Self {
            url: running.url.clone(),
            usage: running.usage.clone(),
        }
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let mut state = self.usage.state();
        state.0 = state.0.saturating_sub(1);
        state.1 = Instant::now();
        self.usage.released.notify_one();
    }
}

impl Engines {
    /// `idle`: [`IDLE`], or less in a test.
    pub fn new(idle: Duration) -> Arc<Self> {
        Arc::new(Self {
            idle,
            tinyasr: Slot::default(),
            whisper: Slot::default(),
            pocket: Slot::default(),
            pocket_english: Slot::default(),
        })
    }

    fn slot(&self, package: VoicePackage) -> &Slot {
        match package {
            VoicePackage::TinyAsr => &self.tinyasr,
            VoicePackage::Whisper => &self.whisper,
            VoicePackage::Pocket => &self.pocket,
            VoicePackage::PocketEnglish => &self.pocket_english,
        }
    }

    /// The engine `package` run by `launch`, started if need be. Requests that
    /// arrive together start it once. The error holds the last lines that the
    /// program wrote on its stderr.
    pub async fn get(self: &Arc<Self>, package: VoicePackage, launch: Launch) -> Result<Lease> {
        let slot = self.slot(package);
        let mut held = slot.lock().await;
        if let Some(running) = held.as_mut()
            && running.launch == launch
            && running.alive()
        {
            return Ok(Lease::new(running));
        }
        if let Some(old) = held.take() {
            old.end().await;
        }
        let mut running = start(launch).await?;
        let lease = Lease::new(&running);
        running.watcher = Some(tokio::spawn(watch(
            Arc::downgrade(slot),
            running.usage.clone(),
            self.idle,
        )));
        *held = Some(running);
        Ok(lease)
    }

    /// Stops an engine at once, used or not: it is removed or replaced.
    pub async fn stop(&self, package: VoicePackage) {
        let mut held = self.slot(package).lock().await;
        if let Some(running) = held.take() {
            running.end().await;
        }
    }

    /// Stops them all: the server ends.
    pub async fn shutdown(&self) {
        tokio::join!(
            self.stop(VoicePackage::TinyAsr),
            self.stop(VoicePackage::Whisper),
            self.stop(VoicePackage::Pocket),
            self.stop(VoicePackage::PocketEnglish)
        );
    }

    #[cfg(test)]
    pub async fn running(&self, package: VoicePackage) -> bool {
        self.slot(package)
            .lock()
            .await
            .as_mut()
            .is_some_and(Running::alive)
    }
}

/// Ends the engine of `slot` once it has no lease for `idle`. Holds nothing
/// that would keep the engines alive.
async fn watch(
    slot: std::sync::Weak<tokio::sync::Mutex<Option<Running>>>,
    usage: Arc<Usage>,
    idle: Duration,
) {
    loop {
        let (users, since) = *usage.state();
        if users > 0 {
            usage.released.notified().await;
        } else if since.elapsed() < idle {
            tokio::time::sleep_until(since + idle).await;
        } else {
            let Some(slot) = slot.upgrade() else {
                return;
            };
            let mut held = slot.lock().await;
            // Leases are made under this lock: look again.
            let (users, since) = *usage.state();
            if users == 0 && since.elapsed() >= idle {
                if let Some(mut running) = held.take() {
                    // This task: not to be aborted while it ends the program.
                    running.watcher = None;
                    running.end().await;
                }
                return;
            }
        }
    }
}

async fn start(launch: Launch) -> Result<Running> {
    let failed = |error: &dyn std::fmt::Display| {
        anyhow!(veloce_i18n::t!("voice.start_failed", error = error))
    };
    // Free when asked; the engine takes it just after.
    let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .and_then(|l| l.local_addr())
        .map_err(|e| failed(&e))?
        .port();
    let with_port = |text: &OsString| match text.to_str() {
        Some(text) => OsString::from(text.replace("{port}", &port.to_string())),
        None => text.clone(),
    };
    let mut command = Command::new(&launch.program);
    command
        .args(launch.args.iter().map(with_port))
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    for name in ["PATH", "HOME"] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    command.envs(launch.env.iter().map(|(k, v)| (k, with_port(v))));
    // Straight to the loopback, whatever proxy the environment names.
    let http = reqwest::Client::builder().no_proxy().build()?;
    let mut child = command.spawn().map_err(|e| failed(&e))?;
    let tail = Arc::new(Mutex::new(Vec::new()));
    let reader = child
        .stderr
        .take()
        .map(|stderr| tokio::spawn(keep_tail(stderr, tail.clone())));
    let url = format!("http://127.0.0.1:{port}");
    let probe = format!("{url}{}", launch.ready);
    let ready = tokio::time::timeout(START, async {
        loop {
            if let Some(status) = child.try_wait().transpose() {
                return Err(status);
            }
            let answer = http.get(&probe).timeout(Duration::from_secs(1)).send();
            if answer.await.is_ok() {
                return Ok(());
            }
            tokio::time::sleep(PROBE_EVERY).await;
        }
    })
    .await;
    let status = match ready {
        Ok(Ok(())) => {
            return Ok(Running {
                launch,
                child,
                url,
                usage: Arc::new(Usage {
                    state: Mutex::new((0, Instant::now())),
                    released: Notify::new(),
                }),
                watcher: None,
            });
        }
        Ok(Err(status)) => Some(status),
        Err(_) => None,
    };
    let _ = child.kill().await;
    // Its last words may still be in the pipe.
    if let Some(reader) = reader {
        let _ = tokio::time::timeout(Duration::from_millis(500), reader).await;
    }
    let said = last_lines(&tail.lock().unwrap_or_else(PoisonError::into_inner));
    Err(match status {
        Some(_) if !said.is_empty() => failed(&said),
        Some(Ok(status)) => failed(&status),
        Some(Err(error)) => failed(&error),
        None => anyhow!("{}\n{said}", veloce_i18n::t!("voice.start_timeout")),
    })
}

/// Reads stderr to its end, so that the engine never blocks on it.
async fn keep_tail(mut from: impl AsyncRead + Unpin, tail: Arc<Mutex<Vec<u8>>>) {
    let mut buffer = [0u8; 1024];
    while let Ok(n @ 1..) = from.read(&mut buffer).await {
        let mut tail = tail.lock().unwrap_or_else(PoisonError::into_inner);
        tail.extend_from_slice(&buffer[..n]);
        let extra = tail.len().saturating_sub(STDERR_KEPT);
        tail.drain(..extra);
    }
}

fn last_lines(tail: &[u8]) -> String {
    let text = String::from_utf8_lossy(tail);
    let lines: Vec<&str> = text.trim_end().lines().collect();
    lines[lines.len().saturating_sub(STDERR_LINES)..].join("\n")
}

#[cfg(test)]
#[path = "engine_tests.rs"]
mod tests;
