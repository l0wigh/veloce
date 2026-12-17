//! Putting an update in place under a running service. systemd kills the whole
//! group of a service it restarts, so the server cannot watch its own restart:
//! it starts a helper outside it, a copy of the binary it runs, which puts the
//! new one in place and brings the old one back if it does not answer.
//!
//! Every file takes its place by a rename: at any moment, the binary of the
//! service is a whole one, the old or the new.

use std::ffi::OsString;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use veloce_i18n::t;

use crate::{service, update};

/// Name of the unit of the helper: never two at once.
const HELPER_UNIT: &str = "veloce-update";
/// Longest life of the helper, in seconds: two slow stops and two waits fit.
pub(crate) const HELPER_LIFETIME: u64 = 600;
/// How long a restarted server has to answer.
const ANSWER_WITHIN: Duration = Duration::from_secs(30);
const PROBE_TIMEOUT: Duration = Duration::from_secs(2);

// What the helper is told; nothing of it is secret. Plain comments: a doc
// comment would be a help to translate, for a hidden command.
#[derive(Debug, Clone, clap::Args)]
pub(crate) struct Job {
    // Binary of the service.
    #[arg(long)]
    pub target: PathBuf,
    // Where the server listens.
    #[arg(long)]
    pub listen: SocketAddr,
    #[arg(long)]
    pub version: String,
    #[arg(long)]
    pub previous: String,
    // Where a failure is told to the server that starts next.
    #[arg(long)]
    pub report: PathBuf,
}

/// Why the last update failed.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Failure {
    pub version: String,
    pub error: String,
}

/// A file next to the binary: a rename between them is atomic.
fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(".");
    name.push(suffix);
    path.with_file_name(name)
}

/// The new binary, before it takes its place.
fn staged(target: &Path) -> PathBuf {
    sibling(target, "update")
}

/// The binary that ran before, which is also the one of the helper.
fn old(target: &Path) -> PathBuf {
    sibling(target, "old")
}

/// Through a temporary file: `to` is whole or untouched.
fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    let temporary = sibling(to, "tmp");
    let done = std::fs::copy(from, &temporary)
        .and_then(|_| std::fs::File::open(&temporary)?.sync_all())
        .and_then(|()| std::fs::rename(&temporary, to));
    if done.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    done
}

/// Read once.
pub(crate) fn take_report(path: &Path) -> Option<Failure> {
    let text = std::fs::read(path).ok()?;
    let _ = std::fs::remove_file(path);
    serde_json::from_slice(&text).ok()
}

fn write_report(job: &Job, error: String) {
    eprintln!("{error}");
    let failure = Failure {
        version: job.version.clone(),
        error,
    };
    let temporary = sibling(&job.report, "tmp");
    let written = serde_json::to_vec(&failure)
        .map_err(std::io::Error::from)
        .and_then(|text| std::fs::write(&temporary, text))
        .and_then(|()| std::fs::rename(&temporary, &job.report));
    if let Err(e) = written {
        eprintln!("{}: {e}", job.report.display());
    }
}

/// Prepares both binaries, then starts the helper through `spawn`. After an
/// error, the binary of the service is as it was.
pub(crate) fn launch(
    job: &Job,
    binary: &[u8],
    spawn: impl FnOnce(&Path, &[OsString]) -> Result<()>,
) -> Result<()> {
    let (new, previous) = (staged(&job.target), old(&job.target));
    let done = update::stage(binary, &new).and_then(|()| {
        copy(&job.target, &previous).with_context(|| previous.display().to_string())?;
        // Left by an earlier attempt: it would be taken for this one.
        let _ = std::fs::remove_file(&job.report);
        let pairs: [(&str, OsString); 5] = [
            ("--target", job.target.clone().into()),
            ("--listen", job.listen.to_string().into()),
            ("--version", job.version.clone().into()),
            ("--previous", job.previous.clone().into()),
            ("--report", job.report.clone().into()),
        ];
        let mut arguments = vec![OsString::from("apply-update")];
        for (name, value) in pairs {
            arguments.extend([name.into(), value]);
        }
        spawn(&previous, &arguments)
    });
    if done.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    done
}

/// Outside the group of the service, which its restart would kill.
pub(crate) fn systemd_run(helper: &Path, arguments: &[OsString]) -> Result<()> {
    let output = std::process::Command::new("systemd-run")
        .args(["--user", "--collect", "--quiet"])
        .arg(format!("--unit={HELPER_UNIT}"))
        // `exec`: a helper that cannot start is an error here.
        .arg("--property=Type=exec")
        .arg(format!("--property=RuntimeMaxSec={HELPER_LIFETIME}"))
        .arg("--")
        .arg(helper)
        .args(arguments)
        .output()
        .context("systemd-run")?;
    ensure!(
        output.status.success(),
        "systemd-run: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(())
}

/// The helper died without a word, and the server is still the old one: the
/// binary of the service is made so too.
pub(crate) fn restore(target: &Path) -> Result<()> {
    let previous = old(target);
    ensure!(
        previous.is_file(),
        t!("app.update.old_missing", path = previous.display())
    );
    copy(&previous, target).with_context(|| target.display().to_string())
}

/// What the helper does to the service.
pub(crate) trait Service {
    fn restart(&mut self) -> Result<()>;
    fn reset_failed(&mut self);
    /// Whether the server answers with this version, waiting at most `within`.
    fn answers(&mut self, version: &str, within: Duration) -> bool;
}

/// The work of the helper. A failure is written to the report.
pub(crate) fn apply(job: &Job, service: &mut impl Service) {
    let previous = old(&job.target);
    // Without the old binary there is no way back: nothing is touched.
    let placed = std::fs::metadata(&previous)
        .and_then(|_| std::fs::rename(staged(&job.target), &job.target));
    if let Err(e) = placed {
        write_report(job, t!("app.update.helper_failed", error = e));
        return;
    }
    let started = service.restart().and_then(|()| {
        ensure!(
            service.answers(&job.version, ANSWER_WITHIN),
            t!("app.update.no_answer", version = job.version)
        );
        Ok(())
    });
    let Err(reason) = started else {
        let _ = std::fs::remove_file(previous);
        return;
    };
    let version = &job.version;
    if let Err(error) = copy(&previous, &job.target) {
        let path = previous.display();
        let text = t!(
            "app.update.not_rolled_back",
            version = version,
            path = path,
            error = error
        );
        write_report(job, text);
        return;
    }
    // Before the restart: the old server reads it as it starts.
    let text = t!(
        "app.update.rolled_back",
        version = version,
        reason = format!("{reason:#}")
    );
    write_report(job, text);
    // Still the old process, if the restart never happened: left at work.
    if service.answers(&job.previous, Duration::ZERO) {
        return;
    }
    service.reset_failed();
    if let Err(e) = service.restart() {
        eprintln!("{e:#}");
    }
}

/// The user service, probed where it listens.
pub(crate) struct Systemd {
    listen: SocketAddr,
}

impl Systemd {
    pub fn new(listen: SocketAddr) -> Self {
        Self { listen }
    }
}

impl Service for Systemd {
    fn restart(&mut self) -> Result<()> {
        service::force_restart()
    }

    fn reset_failed(&mut self) {
        service::reset_failed();
    }

    fn answers(&mut self, version: &str, within: Duration) -> bool {
        let deadline = Instant::now() + within;
        loop {
            if health(self.listen).is_some_and(|found| found == version) {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    }
}

/// The version `GET /health` gives, which needs no token. By hand: a proxy of
/// the environment must not be asked.
pub(crate) fn health(listen: SocketAddr) -> Option<String> {
    let ip = match listen.ip() {
        IpAddr::V4(ip) if ip.is_unspecified() => Ipv4Addr::LOCALHOST.into(),
        IpAddr::V6(ip) if ip.is_unspecified() => Ipv6Addr::LOCALHOST.into(),
        ip => ip,
    };
    let port = listen.port();
    let mut stream = TcpStream::connect_timeout(&SocketAddr::new(ip, port), PROBE_TIMEOUT).ok()?;
    stream.set_read_timeout(Some(PROBE_TIMEOUT)).ok()?;
    stream.set_write_timeout(Some(PROBE_TIMEOUT)).ok()?;
    // A host the server allows, whatever address it listens on.
    let request =
        format!("GET /health HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).ok()?;
    let mut response = String::new();
    stream.take(4096).read_to_string(&mut response).ok()?;
    let (head, body) = response.split_once("\r\n\r\n")?;
    head.starts_with("HTTP/1.1 200").then_some(())?;
    let body: serde_json::Value = serde_json::from_str(body).ok()?;
    Some(body["veloce"].as_str()?.to_owned())
}

#[cfg(all(test, unix))]
#[path = "apply_tests.rs"]
mod tests;
