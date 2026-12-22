//! Processes started with `keep`: they outlive the turn, so this registry, not
//! the turn, owns them. Each runs in its own group, which is signalled only
//! while its leader has not been reaped: its number cannot be another's then.
//!
//! The registry is kept in the Veloce directory, without any process id: a
//! number read back from a file may belong to anyone. One that was running when
//! the server went away comes back unknown: it may have survived, and nothing
//! proves otherwise.

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::AsyncReadExt;
use tokio::process::Child;
use tokio::sync::watch;
use tokio::time::{Instant, timeout};
use veloce_policy::exec;
use veloce_proto::{ProcessInfo, ProcessState};

use crate::shell::Group;

/// Processes running at once in a project.
const MAX_RUNNING: usize = 5;
/// Entries of ended processes kept, all projects together.
const MAX_ENDED: usize = 20;
/// Bytes of a log; half of them, the last ones, survive when it is full.
const LOG_MAX: u64 = 2_000_000;
/// Bytes of a log read to show its last lines.
const TAIL_BYTES: u64 = 16_000;
/// From SIGTERM to SIGKILL, far below what systemd waits for.
const GRACE: Duration = Duration::from_secs(2);
/// How long the pipes are still read once the process has ended.
const DRAIN: Duration = Duration::from_secs(1);
/// How often the end of a process is looked for.
const POLL: Duration = Duration::from_millis(100);
/// How long a start waits, to tell of a failure at once.
const SETTLE: Duration = Duration::from_secs(1);

/// Who started a process.
#[derive(Debug, Clone)]
pub struct Owner {
    /// Canonical folder.
    pub project: String,
    pub bot: String,
    pub conversation: Option<i64>,
}

/// What is being deleted: its processes are stopped and none may start.
#[derive(Debug, Clone, PartialEq)]
pub enum Doomed {
    Conversation(i64),
    Bot(String),
}

impl Doomed {
    fn covers(&self, bot: &str, conversation: Option<i64>) -> bool {
        match self {
            Doomed::Conversation(id) => conversation == Some(*id),
            Doomed::Bot(name) => name == bot,
        }
    }
}

struct Entry {
    info: ProcessInfo,
    /// Nothing left to tell its bot about its end.
    reported: bool,
    /// Its start is still waited for: the outcome says it all.
    settling: bool,
    /// Present while it runs; dropping it stops the process too.
    stop: Option<watch::Sender<bool>>,
}

#[derive(Default)]
struct State {
    /// Last number given; never given again.
    last: u32,
    entries: BTreeMap<u32, Entry>,
    closing: bool,
    doomed: Vec<Doomed>,
}

pub struct Processes {
    dir: PathBuf,
    /// Held as long as this lives: one server writes the registry at a time.
    _lock: File,
    state: Mutex<State>,
    changed: watch::Sender<u64>,
}

impl std::fmt::Debug for Processes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Processes").field("dir", &self.dir).finish()
    }
}

/// While this lives, what it names starts nothing; dropped, its entries go.
pub struct Removal {
    processes: Arc<Processes>,
    doomed: Vec<Doomed>,
}

impl Drop for Removal {
    fn drop(&mut self) {
        let mut state = self.processes.lock();
        let gone: Vec<u32> = state
            .entries
            .iter()
            .filter(|(_, e)| {
                let info = &e.info;
                let covers = |d: &Doomed| d.covers(&info.bot, info.conversation);
                self.doomed.iter().any(covers)
            })
            .map(|(n, _)| *n)
            .collect();
        for number in gone {
            self.processes.erase(&mut state, number);
        }
        for doomed in &self.doomed {
            if let Some(i) = state.doomed.iter().position(|d| d == doomed) {
                state.doomed.swap_remove(i);
            }
        }
        self.processes.save(&state);
    }
}

struct Settling<'a>(&'a Processes, u32);

impl Drop for Settling<'_> {
    fn drop(&mut self) {
        if let Some(entry) = self.0.lock().entries.get_mut(&self.1) {
            entry.settling = false;
        }
    }
}

fn now() -> u64 {
    let since = std::time::UNIX_EPOCH.elapsed().unwrap_or_default();
    since.as_secs()
}

/// A file that only its owner reads.
fn private() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
}

/// How it ended, for people and models alike.
fn ending(info: &ProcessInfo) -> String {
    match (info.state, info.code) {
        (ProcessState::Running, _) => "running".into(),
        (ProcessState::Stopped, _) => "stopped".into(),
        (ProcessState::Unknown, _) => "state unknown".into(),
        (ProcessState::Exited, Some(code)) => format!("exited with status {code}"),
        (ProcessState::Exited, None) => "exited".into(),
    }
}

impl Processes {
    /// The registry of the Veloce directory `global`; `None` if another server
    /// holds it, or it cannot be written.
    pub fn open(global: &Path) -> Option<Arc<Self>> {
        let dir = global.join("processes");
        std::fs::create_dir_all(&dir).ok()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).ok()?;
        }
        let lock = private().open(dir.join("lock")).ok()?;
        lock.try_lock().ok()?;
        let mut state = State::default();
        let saved: Value = std::fs::read(dir.join("processes.json"))
            .ok()
            .and_then(|text| serde_json::from_slice(&text).ok())
            .unwrap_or_default();
        state.last = saved["last"].as_u64().unwrap_or(0) as u32;
        for saved in saved["entries"].as_array().into_iter().flatten() {
            let Ok(mut info) = serde_json::from_value::<ProcessInfo>(saved["info"].clone()) else {
                continue;
            };
            let mut reported = saved["reported"] == true;
            // The server that ran it is gone; the process may have survived it.
            // No number of it was kept, so its end cannot be proven: unknown.
            // No end is known, so there is nothing left to tell of one.
            if info.state == ProcessState::Running {
                (info.state, reported) = (ProcessState::Unknown, true);
            }
            state.last = state.last.max(info.number);
            let entry = Entry {
                info,
                reported,
                settling: false,
                stop: None,
            };
            state.entries.insert(entry.info.number, entry);
        }
        Some(Arc::new(Self {
            dir,
            _lock: lock,
            state: Mutex::new(state),
            changed: watch::channel(0).0,
        }))
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn log_path(&self, number: u32) -> PathBuf {
        self.dir.join(format!("{number}.log"))
    }

    /// Writes the registry, whole or not at all, and tells who watches.
    fn save(&self, state: &State) {
        let entries: Vec<Value> = state
            .entries
            .values()
            .map(|e| json!({"info": e.info, "reported": e.reported}))
            .collect();
        let text = json!({"last": state.last, "entries": entries}).to_string();
        let temporary = self.dir.join("processes.tmp");
        let written = private()
            .truncate(true)
            .open(&temporary)
            .and_then(|mut file| file.write_all(text.as_bytes()))
            .and_then(|()| std::fs::rename(&temporary, self.dir.join("processes.json")));
        if let Err(e) = written {
            eprintln!("{}: {e}", self.dir.display());
        }
        self.changed.send_modify(|n| *n += 1);
    }

    /// Changes at each start and end.
    pub fn watch(&self) -> watch::Receiver<u64> {
        self.changed.subscribe()
    }

    /// All of them, oldest first.
    pub fn list(&self) -> Vec<ProcessInfo> {
        self.lock()
            .entries
            .values()
            .map(|e| e.info.clone())
            .collect()
    }

    pub fn get(&self, number: u32) -> Option<ProcessInfo> {
        self.lock().entries.get(&number).map(|e| e.info.clone())
    }

    /// The last `lines` lines of its log.
    pub fn tail(&self, number: u32, lines: usize) -> String {
        let read = || -> io::Result<Vec<u8>> {
            let mut file = File::open(self.log_path(number))?;
            let length = file.metadata()?.len();
            file.seek(SeekFrom::Start(length.saturating_sub(TAIL_BYTES)))?;
            let mut bytes = Vec::new();
            file.take(TAIL_BYTES).read_to_end(&mut bytes)?;
            Ok(bytes)
        };
        let text = String::from_utf8_lossy(&read().unwrap_or_default()).into_owned();
        let skipped = text.lines().count().saturating_sub(lines);
        text.lines()
            .skip(skipped)
            .map(|line| format!("{line}\n"))
            .collect()
    }

    /// Whether one more may start for `owner`.
    fn room(state: &State, owner: &Owner) -> Result<(), String> {
        let doomed = |d: &Doomed| d.covers(&owner.bot, owner.conversation);
        if state.closing || state.doomed.iter().any(doomed) {
            return Err("nothing can be kept running now: Veloce is closing it".into());
        }
        let running = state
            .entries
            .values()
            .filter(|e| e.info.state == ProcessState::Running && e.info.project == owner.project);
        if running.count() >= MAX_RUNNING {
            return Err(format!(
                "{MAX_RUNNING} processes already run in this project; stop one first"
            ));
        }
        Ok(())
    }

    /// Launches `info`, its log emptied.
    fn launch(self: &Arc<Self>, info: &ProcessInfo) -> Result<watch::Sender<bool>, String> {
        let log = private()
            .truncate(true)
            .open(self.log_path(info.number))
            .map_err(|e| e.to_string())?;
        let child = exec::command(&info.command, Path::new(&info.project))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        let (stop, stopped) = watch::channel(false);
        // Made here: a task dropped before it ever ran kills the group too.
        let group = Group(child.id());
        tokio::spawn(supervise(
            self.clone(),
            info.number,
            group,
            child,
            stopped,
            Log { file: log, size: 0 },
        ));
        Ok(stop)
    }

    /// Starts `command` and gives its number. The check and the launch are made
    /// under one lock.
    pub fn start(self: &Arc<Self>, command: &str, owner: Owner) -> Result<u32, String> {
        let mut state = self.lock();
        Self::room(&state, &owner)?;
        let info = ProcessInfo {
            number: state.last + 1,
            command: command.to_owned(),
            project: owner.project,
            bot: owner.bot,
            conversation: owner.conversation,
            started: now(),
            ended: None,
            state: ProcessState::Running,
            code: None,
        };
        let number = info.number;
        let stop = Some(self.launch(&info)?);
        state.last = number;
        let entry = Entry {
            info,
            reported: false,
            settling: true,
            stop,
        };
        state.entries.insert(number, entry);
        let ended: Vec<u32> = state
            .entries
            .iter()
            .filter(|(_, e)| e.stop.is_none())
            .map(|(n, _)| *n)
            .collect();
        for &old in &ended[..ended.len().saturating_sub(MAX_ENDED)] {
            self.erase(&mut state, old);
        }
        self.save(&state);
        Ok(number)
    }

    /// Waits a moment after `start`: a command that fails does it at once.
    pub async fn settle(&self, number: u32) -> Option<ProcessInfo> {
        let settling = Settling(self, number);
        let _ = timeout(SETTLE, self.ended(number)).await;
        let mut state = self.lock();
        let info = state.entries.get_mut(&number).map(|entry| {
            // Its caller is told now.
            entry.reported |= entry.info.state != ProcessState::Running;
            entry.info.clone()
        });
        self.save(&state);
        drop(state);
        drop(settling);
        info
    }

    /// Runs again the recorded command of an ended process, for the human.
    pub fn restart(self: &Arc<Self>, number: u32) -> Result<(), String> {
        let mut state = self.lock();
        let mut info = state
            .entries
            .get(&number)
            .map(|e| e.info.clone())
            .ok_or_else(|| unknown(number))?;
        if info.state == ProcessState::Running {
            return Err(format!("p{number} is already running"));
        }
        let owner = Owner {
            project: info.project.clone(),
            bot: info.bot.clone(),
            conversation: info.conversation,
        };
        Self::room(&state, &owner)?;
        (info.state, info.code, info.ended) = (ProcessState::Running, None, None);
        info.started = now();
        let stop = Some(self.launch(&info)?);
        let entry = Entry {
            info,
            reported: false,
            settling: false,
            stop,
        };
        state.entries.insert(number, entry);
        self.save(&state);
        Ok(())
    }

    /// Over once it does not run.
    async fn ended(&self, number: u32) {
        let mut changes = self.watch();
        while self
            .get(number)
            .is_some_and(|i| i.state == ProcessState::Running)
        {
            if changes.changed().await.is_err() {
                return;
            }
        }
    }

    /// Stops it and waits for its end.
    pub async fn stop(&self, number: u32) -> Result<(), String> {
        {
            let state = self.lock();
            let entry = state.entries.get(&number).ok_or_else(|| unknown(number))?;
            // No number of it was kept: it cannot be signalled, and calling it
            // stopped would be a proof we do not have.
            if entry.info.state == ProcessState::Unknown {
                return Err(format!(
                    "p{number} may still be running: its state is unknown and no process number was kept to signal it"
                ));
            }
            if let Some(stop) = &entry.stop {
                let _ = stop.send(true);
            }
        }
        self.ended(number).await;
        Ok(())
    }

    fn erase(&self, state: &mut State, number: u32) {
        // Dropped with its sender, a running process is stopped.
        state.entries.remove(&number);
        let _ = std::fs::remove_file(self.log_path(number));
    }

    /// Forgets an ended process and its log.
    pub fn clear(&self, number: u32) -> Result<(), String> {
        let mut state = self.lock();
        let entry = state.entries.get(&number).ok_or_else(|| unknown(number))?;
        if entry.stop.is_some() {
            return Err(format!("p{number} is running: stop it first"));
        }
        self.erase(&mut state, number);
        self.save(&state);
        Ok(())
    }

    /// Stops the processes of what is about to be deleted.
    pub fn remove(self: &Arc<Self>, doomed: Vec<Doomed>) -> Removal {
        let mut state = self.lock();
        state.doomed.extend(doomed.iter().cloned());
        for entry in state.entries.values() {
            let info = &entry.info;
            let covered = doomed
                .iter()
                .any(|d| d.covers(&info.bot, info.conversation));
            if let Some(stop) = entry.stop.as_ref().filter(|_| covered) {
                let _ = stop.send(true);
            }
        }
        Removal {
            processes: self.clone(),
            doomed,
        }
    }

    /// Stops everything, for good: the server is ending.
    pub async fn shutdown(&self) {
        let running: Vec<u32> = {
            let mut state = self.lock();
            state.closing = true;
            state
                .entries
                .iter()
                .filter_map(|(n, e)| {
                    let _ = e.stop.as_ref()?.send(true);
                    Some(*n)
                })
                .collect()
        };
        let all = async {
            for number in running {
                self.ended(number).await;
            }
        };
        let _ = timeout(GRACE + DRAIN + DRAIN, all).await;
    }

    /// The line that reminds a bot of what runs in its project, if anything.
    pub fn reminder(&self, project: &str) -> Option<String> {
        let state = self.lock();
        let running: Vec<String> = state
            .entries
            .values()
            .map(|e| &e.info)
            .filter(|i| i.state == ProcessState::Running && i.project == project)
            .map(|i| {
                let command: String = i.command.chars().take(60).collect();
                let minutes = now().saturating_sub(i.started) / 60;
                format!("p{} `{}` ({minutes} min)", i.number, command.escape_debug())
            })
            .collect();
        (!running.is_empty()).then(|| {
            format!(
                "[Veloce: still running in this project, see `job`: {}]",
                running.join(", ")
            )
        })
    }

    /// The ends this bot has not been told of in this conversation, once.
    pub fn deaths(&self, owner: &Owner) -> Option<String> {
        let mut state = self.lock();
        let told: Vec<String> = state
            .entries
            .values_mut()
            .filter(|e| {
                !e.reported
                    && !e.settling
                    && e.info.state == ProcessState::Exited
                    && e.info.bot == owner.bot
                    && e.info.conversation == owner.conversation
                    && e.info.project == owner.project
            })
            .map(|e| {
                e.reported = true;
                format!(
                    "[Veloce: process p{} `{}` {} on its own]",
                    e.info.number,
                    e.info.command.escape_debug(),
                    ending(&e.info)
                )
            })
            .collect();
        if told.is_empty() {
            return None;
        }
        self.save(&state);
        Some(told.join("\n"))
    }

    /// What `job` answers about a process of the project, `stop` or not.
    pub async fn job(&self, owner: &Owner, number: u32, stop: bool) -> Result<String, String> {
        let mine = |i: &ProcessInfo| i.project == owner.project;
        if !self.get(number).is_some_and(|i| mine(&i)) {
            return Err(format!("no process p{number} in this project"));
        }
        if stop {
            self.stop(number).await?;
        }
        let info = self.get(number).ok_or_else(|| unknown(number))?;
        {
            let mut state = self.lock();
            if let Some(entry) = state.entries.get_mut(&number)
                && entry.info.state != ProcessState::Running
                && entry.info.bot == owner.bot
                && entry.info.conversation == owner.conversation
            {
                entry.reported = true;
            }
        }
        let ran = info.ended.unwrap_or_else(now).saturating_sub(info.started);
        Ok(format!(
            "p{number} {} after {ran} s: {}\n{}",
            ending(&info),
            info.command,
            self.tail(number, 30)
        ))
    }
}

fn unknown(number: u32) -> String {
    format!("no process p{number}")
}

/// The output of a process, in a file of bounded size.
struct Log {
    file: File,
    size: u64,
}

impl Log {
    fn push(&mut self, bytes: &[u8]) -> io::Result<()> {
        if self.size + bytes.len() as u64 > LOG_MAX {
            let kept = self.size.min(LOG_MAX / 2);
            let mut end = vec![0; kept as usize];
            self.file.seek(SeekFrom::Start(self.size - kept))?;
            self.file.read_exact(&mut end)?;
            self.file.set_len(0)?;
            self.file.rewind()?;
            self.file.write_all(&end)?;
            self.size = kept;
        }
        self.file.write_all(bytes)?;
        self.size += bytes.len() as u64;
        Ok(())
    }
}

/// Whether the child has ended, leaving it to be reaped: its number stays its
/// own until then.
#[cfg(unix)]
fn has_exited(child: &mut Child) -> bool {
    let Some(pid) = child.id() else {
        return true;
    };
    // SAFETY: `siginfo_t` is plain data, valid when zeroed.
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    let options = libc::WEXITED | libc::WNOHANG | libc::WNOWAIT;
    // SAFETY: `info` is a valid place to write to.
    let done = unsafe { libc::waitid(libc::P_PID, pid as libc::id_t, &mut info, options) };
    // SAFETY: filled by `waitid`, or still zeroed.
    done != 0 || unsafe { info.si_pid() } != 0
}

#[cfg(not(unix))]
fn has_exited(child: &mut Child) -> bool {
    !matches!(child.try_wait(), Ok(None))
}

fn terminate(pid: Option<u32>) {
    #[cfg(unix)]
    if let Some(pid) = pid {
        // SAFETY: `kill` has no memory precondition.
        unsafe { libc::kill(-(pid as i32), libc::SIGTERM) };
    }
    #[cfg(not(unix))]
    let _ = pid;
}

/// Follows one process to its end. Alone to signal its group, so never after it
/// has reaped it.
async fn supervise(
    processes: Arc<Processes>,
    number: u32,
    mut group: Group,
    mut child: Child,
    mut stop: watch::Receiver<bool>,
    mut log: Log,
) {
    let (mut out, mut err) = (child.stdout.take(), child.stderr.take());
    let (mut a, mut b) = ([0; 8192], [0; 8192]);
    // Set once stopped: when it is killed for good.
    let mut deadline: Option<Instant> = None;
    let mut exited: Option<Instant> = None;
    let mut tick = tokio::time::interval(POLL);
    loop {
        tokio::select! {
            read = async { out.as_mut()?.read(&mut a).await.ok() }, if out.is_some() => {
                match read {
                    // A full disk only loses the log.
                    Some(n @ 1..) => drop(log.push(&a[..n])),
                    _ => out = None,
                }
            }
            read = async { err.as_mut()?.read(&mut b).await.ok() }, if err.is_some() => {
                match read {
                    Some(n @ 1..) => drop(log.push(&b[..n])),
                    _ => err = None,
                }
            }
            // An error too: its entry is gone.
            _ = stop.changed(), if deadline.is_none() => {
                terminate(group.0);
                deadline = Some(Instant::now() + GRACE);
            }
            _ = tick.tick() => {}
        }
        if exited.is_none() && has_exited(&mut child) {
            exited = Some(Instant::now());
            // Nothing is left behind a command that has ended by itself.
            if deadline.is_none() {
                group.kill();
            }
        }
        if let Some(at) = exited
            && (out.is_none() && err.is_none() || at.elapsed() >= DRAIN)
        {
            break;
        }
        if deadline.is_some_and(|d| Instant::now() >= d) {
            group.kill();
        }
    }
    group.kill();
    // Reaped from here on: no more signals.
    group.0 = None;
    let status = child.wait().await.ok();
    let code = status.and_then(|status| {
        #[cfg(unix)]
        let signal = std::os::unix::process::ExitStatusExt::signal(&status).map(|s| 128 + s);
        #[cfg(not(unix))]
        let signal = None;
        status.code().or(signal)
    });
    // A signal sent to the whole service reaches the server a moment later.
    if deadline.is_none() {
        tokio::time::sleep(POLL).await;
    }
    let mut state = processes.lock();
    let by_us = deadline.is_some() || state.closing;
    let Some(entry) = state.entries.get_mut(&number) else {
        return;
    };
    entry.stop = None;
    entry.info.state = if by_us {
        ProcessState::Stopped
    } else {
        ProcessState::Exited
    };
    entry.reported |= by_us;
    (entry.info.code, entry.info.ended) = (code, Some(now()));
    processes.save(&state);
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn folder(test: &str) -> PathBuf {
        let name = format!("veloce-keep-{test}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(folder.join("ws")).unwrap();
        folder.canonicalize().unwrap()
    }

    fn owner(root: &Path, bot: &str, conversation: i64) -> Owner {
        Owner {
            project: root.join("ws").display().to_string(),
            bot: bot.into(),
            conversation: Some(conversation),
        }
    }

    async fn written(file: &Path) -> String {
        for _ in 0..500 {
            match std::fs::read_to_string(file) {
                Ok(text) if text.ends_with('\n') => return text,
                _ => tokio::time::sleep(Duration::from_millis(10)).await,
            }
        }
        panic!("nothing written in {}", file.display());
    }

    /// Gone, or only waiting to be reaped by whoever inherited it.
    async fn gone(pid: &str) -> bool {
        let status = format!("/proc/{}/status", pid.trim());
        for _ in 0..200 {
            match std::fs::read_to_string(&status) {
                Ok(status) if !status.contains("State:\tZ") => {}
                _ => return true,
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        false
    }

    async fn over(processes: &Processes, number: u32) -> ProcessInfo {
        timeout(Duration::from_secs(10), processes.ended(number))
            .await
            .unwrap();
        processes.get(number).unwrap()
    }

    /// Opens the registry again once the previous server has let it go.
    async fn reopen(root: &Path) -> Arc<Processes> {
        for _ in 0..100 {
            if let Some(processes) = Processes::open(root) {
                return processes;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the registry stays locked");
    }

    #[tokio::test]
    async fn five_at_most_run_in_a_project_however_they_are_started() {
        let root = folder("limit");
        let processes = Processes::open(&root).unwrap();
        let starts: Vec<_> = (0..8)
            .map(|_| {
                let (processes, owner) = (processes.clone(), owner(&root, "a", 1));
                tokio::spawn(async move { processes.start("sleep 30", owner) })
            })
            .collect();
        let mut started = 0;
        for start in starts {
            started += u32::from(start.await.unwrap().is_ok());
        }
        assert_eq!(started, 5);
        // Another project has its own five.
        let mut elsewhere = owner(&root, "a", 1);
        elsewhere.project = root.display().to_string();
        processes.start("sleep 30", elsewhere).unwrap();
        // A launch that fails takes no place.
        processes.stop(1).await.unwrap();
        let mut nowhere = owner(&root, "a", 1);
        nowhere.project = root.join("absent").display().to_string();
        assert!(processes.start("sleep 30", nowhere).is_err());
        processes.start("sleep 30", owner(&root, "a", 1)).unwrap();
        processes.shutdown().await;
        assert!(
            processes
                .list()
                .iter()
                .all(|i| i.state == ProcessState::Stopped)
        );
        assert!(processes.start("sleep 1", owner(&root, "a", 1)).is_err());
    }

    #[tokio::test]
    async fn stopping_ends_the_whole_group_even_one_that_ignores_sigterm() {
        let root = folder("group");
        let processes = Processes::open(&root).unwrap();
        let line = "trap '' TERM; sleep 30 & echo $! > pid; wait";
        let number = processes.start(line, owner(&root, "a", 1)).unwrap();
        let pid = written(&root.join("ws/pid")).await;
        let start = Instant::now();
        processes.stop(number).await.unwrap();
        assert!(start.elapsed() < GRACE + DRAIN + DRAIN);
        assert!(gone(&pid).await);
        assert_eq!(processes.get(number).unwrap().state, ProcessState::Stopped);
    }

    #[tokio::test]
    async fn nothing_is_left_behind_a_command_that_ends_by_itself() {
        let root = folder("orphan");
        let processes = Processes::open(&root).unwrap();
        let line = "sleep 30 >/dev/null 2>&1 & echo $! > pid; exit 4";
        let number = processes.start(line, owner(&root, "a", 1)).unwrap();
        let info = over(&processes, number).await;
        assert_eq!((info.state, info.code), (ProcessState::Exited, Some(4)));
        assert!(gone(&written(&root.join("ws/pid")).await).await);
    }

    #[tokio::test]
    async fn the_log_stays_bounded_and_keeps_its_end() {
        let root = folder("log");
        let processes = Processes::open(&root).unwrap();
        let line = "head -c 5000000 /dev/zero | tr '\\0' x; echo; echo last";
        let number = processes.start(line, owner(&root, "a", 1)).unwrap();
        over(&processes, number).await;
        let log = processes.log_path(number);
        assert!(std::fs::metadata(&log).unwrap().len() <= LOG_MAX);
        assert!(processes.tail(number, 1) == "last\n");
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&log), 0o600);
            assert_eq!(mode(&root.join("processes/processes.json")), 0o600);
            assert_eq!(mode(&root.join("processes")), 0o700);
        }
        processes.clear(number).unwrap();
        assert!(!log.exists() && processes.list().is_empty());
    }

    #[tokio::test]
    async fn an_unexpected_end_is_told_once_to_who_started_it() {
        let root = folder("death");
        let processes = Processes::open(&root).unwrap();
        let mine = owner(&root, "a", 1);
        let number = processes.start("sleep 0.3; exit 2", mine.clone()).unwrap();
        // Not while its start is waited for.
        assert_eq!(processes.deaths(&mine), None);
        over(&processes, number).await;
        processes.lock().entries.get_mut(&number).unwrap().settling = false;
        assert_eq!(processes.deaths(&owner(&root, "b", 1)), None);
        assert_eq!(processes.deaths(&owner(&root, "a", 2)), None);
        let told = processes.deaths(&mine).unwrap();
        assert!(told.contains("p1") && told.contains("status 2"), "{told}");
        assert_eq!(processes.deaths(&mine), None);
        // One that fails at once is told by its start only.
        let failed = processes.start("exit 1", mine.clone()).unwrap();
        assert_eq!(processes.settle(failed).await.unwrap().code, Some(1));
        assert_eq!(processes.deaths(&mine), None);
    }

    #[tokio::test]
    async fn after_a_restart_entries_are_unknown_and_numbers_go_on() {
        let root = folder("restart");
        let processes = Processes::open(&root).unwrap();
        let mine = owner(&root, "a", 1);
        processes.start("sleep 30", mine.clone()).unwrap();
        // One server at a time.
        assert!(Processes::open(&root).is_none());
        let saved = std::fs::read(root.join("processes/processes.json")).unwrap();
        processes.shutdown().await;
        drop(processes);
        // As a server killed while it ran would leave it.
        std::fs::write(root.join("processes/processes.json"), saved).unwrap();
        let processes = reopen(&root).await;
        // Running when the server went away is unknown, not a proven stop.
        assert_eq!(processes.get(1).unwrap().state, ProcessState::Unknown);
        assert_eq!(processes.deaths(&mine), None);
        // No number of it was kept: it cannot be stopped.
        assert!(processes.stop(1).await.is_err());
        // A clean restart does not launder it into a proven stop either.
        assert_eq!(processes.start("sleep 30", mine.clone()).unwrap(), 2);
        processes.shutdown().await;
        drop(processes);
        let processes = reopen(&root).await;
        assert_eq!(processes.get(1).unwrap().state, ProcessState::Unknown);
        assert_eq!(processes.get(2).unwrap().state, ProcessState::Stopped);
        // An explicit restart runs the recorded command again.
        processes.restart(1).unwrap();
        assert_eq!(processes.get(1).unwrap().state, ProcessState::Running);
        assert_eq!(processes.start("sleep 30", mine).unwrap(), 3);
        processes.shutdown().await;
    }

    #[test]
    fn a_group_dies_with_a_runtime_that_never_followed_it() {
        let root = folder("dropped");
        let pid = root.join("ws/pid");
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let processes = Processes::open(&root).unwrap();
        runtime.block_on(async {
            let line = "sleep 30 & echo $! > pid; wait";
            processes.start(line, owner(&root, "a", 1)).unwrap();
            // Without yielding: the task never runs.
            while !std::fs::read_to_string(&pid).is_ok_and(|s| s.ends_with('\n')) {
                std::thread::sleep(Duration::from_millis(10));
            }
        });
        drop(runtime);
        let pid = std::fs::read_to_string(&pid).unwrap();
        let after = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        assert!(after.block_on(gone(&pid)));
    }

    #[test]
    fn a_setsid_descendant_outlives_the_server_killed_while_it_ran() {
        // Known limit, documented in docs/PROGRESS.md (bloc 3): when the server
        // goes away the group is killed, but a descendant that called setsid
        // sits in its own session and is not signalled.
        let root = folder("setsid");
        let escaped = root.join("ws/escaped");
        let grouped = root.join("ws/grouped");
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let processes = Processes::open(&root).unwrap();
        runtime.block_on(async {
            // The escaped one writes its number once setsid has run: waiting
            // for the file makes the kill below deterministic.
            let line = "setsid sh -c 'echo $$ > escaped; exec sleep 30' & \
             sleep 30 & echo $! > grouped; wait";
            processes.start(line, owner(&root, "a", 1)).unwrap();
            // Without yielding: the task never runs.
            while !std::fs::read_to_string(&escaped).is_ok_and(|s| s.ends_with('\n'))
                || !std::fs::read_to_string(&grouped).is_ok_and(|s| s.ends_with('\n'))
            {
                std::thread::sleep(Duration::from_millis(10));
            }
        });
        // The server goes away without a word: runtime and registry dropped.
        drop(runtime);
        drop(processes);
        let after = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        // The group is killed with the server...
        let grouped = std::fs::read_to_string(&grouped).unwrap();
        assert!(after.block_on(gone(&grouped)));
        // ...but the setsid descendant is not: it may still be running.
        let pid = std::fs::read_to_string(&escaped).unwrap();
        let status = format!("/proc/{}/status", pid.trim());
        assert!(
            std::fs::read_to_string(&status).is_ok_and(|s| !s.contains("State:\tZ")),
            "the setsid descendant is gone"
        );
        // What the registry makes of it: unknown, never a proven stop.
        let processes = after.block_on(reopen(&root));
        assert_eq!(processes.get(1).unwrap().state, ProcessState::Unknown);
        // Cleaned up by hand: nothing in the registry can reach it.
        let number: i32 = pid.trim().parse().unwrap();
        // SAFETY: `kill` has no memory precondition.
        unsafe { libc::kill(number, libc::SIGKILL) };
    }

    #[tokio::test]
    async fn run_again_once_and_removed_with_what_owns_it() {
        let root = folder("again");
        let processes = Processes::open(&root).unwrap();
        let mine = owner(&root, "a", 1);
        let number = processes.start("echo run; sleep 30", mine.clone()).unwrap();
        processes.stop(number).await.unwrap();
        processes.restart(number).unwrap();
        assert!(processes.restart(number).is_err());
        assert!(processes.clear(number).is_err());
        let removal = processes.remove(vec![Doomed::Conversation(1)]);
        over(&processes, number).await;
        // Nothing starts while it is being deleted.
        assert!(processes.start("sleep 1", mine.clone()).is_err());
        assert!(processes.restart(number).is_err());
        drop(removal);
        assert!(processes.list().is_empty());
        assert!(!processes.log_path(number).exists());
        let other = processes.start("sleep 30", mine).unwrap();
        drop(processes.remove(vec![Doomed::Bot("a".into())]));
        assert!(processes.get(other).is_none());
    }

    #[tokio::test]
    async fn job_only_knows_the_processes_of_its_project() {
        let root = folder("job");
        let processes = Processes::open(&root).unwrap();
        let mine = owner(&root, "a", 1);
        let number = processes.start("echo up; sleep 30", mine.clone()).unwrap();
        while processes.tail(number, 1).is_empty() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let mut stranger = mine.clone();
        stranger.project = root.display().to_string();
        assert!(processes.job(&stranger, number, true).await.is_err());
        assert_eq!(processes.reminder(&stranger.project), None);
        assert!(processes.reminder(&mine.project).unwrap().contains("p1"));
        // Another bot of the project may.
        let other = owner(&root, "b", 2);
        let said = processes.job(&other, number, true).await.unwrap();
        assert!(
            said.starts_with("p1 stopped") && said.contains("up\n"),
            "{said}"
        );
        assert_eq!(processes.reminder(&mine.project), None);
    }
}
