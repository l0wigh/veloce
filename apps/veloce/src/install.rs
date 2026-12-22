//! `veloce install claude|vibe`, and `providers.install`: the same code installs
//! Claude Code with the official installer of Anthropic, or Mistral Vibe with
//! the one of Mistral (`uv`, then `vibe` and `vibe-acp`), without a human.
//!
//! The installer is a shell script downloaded over HTTPS and run by `bash`
//! with its input from a pipe, as `curl … | bash` does. It never runs with
//! `sudo`: a `sudo` that always fails comes first in its `PATH`, and it
//! installs into `~/.local/bin`. Nothing comes from the client: not the URL,
//! not a path, not an argument.
//!
//! For tests only, variables replace the script (a local file instead of
//! the download) and the shell that runs it (`VELOCE_TEST_CLAUDE_INSTALLER_*`,
//! `VELOCE_TEST_VIBE_INSTALLER_*`); a test must also use a temporary `HOME`.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use anyhow::{Context as _, Result, bail, ensure};
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWriteExt as _};
use tokio::sync::mpsc;
use veloce_core::config::ProviderKind;
use veloce_i18n::t;

use crate::providers::{find_program, version};

/// The official installer of Claude Code. HTTPS only.
pub const INSTALLER_URL: &str = "https://claude.ai/install.sh";
/// The one of Mistral Vibe (it redirects to GitHub, over HTTPS too).
pub const VIBE_INSTALLER_URL: &str = "https://mistral.ai/vibe/install.sh";

/// A program that veloce knows how to install: the only thing a client names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Program {
    Claude,
    Vibe,
}

impl Program {
    pub fn of_kind(kind: ProviderKind) -> Option<Self> {
        match kind {
            ProviderKind::ClaudeCode => Some(Self::Claude),
            ProviderKind::MistralVibe => Some(Self::Vibe),
            _ => None,
        }
    }

    /// The programs it puts in `~/.local/bin`; the first one answers `--version`.
    fn binaries(self) -> &'static [&'static str] {
        match self {
            Self::Claude => &["claude"],
            Self::Vibe => &["vibe-acp", "vibe"],
        }
    }

    fn url(self) -> &'static str {
        match self {
            Self::Claude => INSTALLER_URL,
            Self::Vibe => VIBE_INSTALLER_URL,
        }
    }

    /// For a human.
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Vibe => "Mistral Vibe",
        }
    }

    /// `veloce login <this>`.
    pub fn login_name(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Vibe => "mistral-vibe",
        }
    }

    /// `veloce install <this>`.
    pub fn install_name(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Vibe => "vibe",
        }
    }

    /// Variables read by tests only: a release build ignores them
    /// (`debug_assertions` is off), so that nobody can point the installer at
    /// another script.
    fn test_var(self, what: &str) -> String {
        let program = match self {
            Self::Claude => "CLAUDE",
            Self::Vibe => "VIBE",
        };
        format!("VELOCE_TEST_{program}_INSTALLER_{what}")
    }
}

const MAX_SCRIPT: usize = 2_000_000;
const MAX_LINE: usize = 400;
/// Downloads included: the installer fetches the program itself.
const TIMEOUT: Duration = Duration::from_secs(15 * 60);

/// Where the script comes from.
#[derive(Debug, Clone)]
pub enum Source {
    Url(String),
    File(PathBuf),
}

/// What is downloaded, and what runs it.
#[derive(Debug, Clone)]
pub struct Installer {
    pub program: Program,
    pub source: Source,
    pub shell: String,
    /// Replaces `HOME` and `PATH` for the installer and the search of
    /// `claude`; a test gives a temporary home, the real ones are used else.
    pub home: Option<PathBuf>,
    pub path: Option<OsString>,
}

impl Installer {
    pub fn official(program: Program) -> Self {
        Self {
            program,
            source: Source::Url(program.url().into()),
            shell: "bash".into(),
            home: None,
            path: None,
        }
    }

    fn home(&self) -> Option<PathBuf> {
        let real = || std::env::var_os("HOME").filter(|h| !h.is_empty());
        self.home.clone().or_else(|| real().map(PathBuf::from))
    }

    fn path(&self) -> OsString {
        let real = || std::env::var_os("PATH").unwrap_or_default();
        self.path.clone().unwrap_or_else(real)
    }

    /// The directory where the installer puts the program.
    fn local_bin(&self) -> Option<PathBuf> {
        self.home().map(|h| h.join(".local").join("bin"))
    }

    /// The program in the `PATH`, else in `~/.local/bin`; all of its binaries
    /// must be there. Gives the first.
    pub fn locate(&self) -> Option<PathBuf> {
        let path = self.path();
        let mut found = self.program.binaries().iter().map(|name| {
            find_program(name, &path).or_else(|| {
                let file = self.local_bin()?.join(name);
                find_program(file.to_str()?, &path)
            })
        });
        let first = found.next()??;
        found.all(|other| other.is_some()).then_some(first)
    }

    fn in_path(&self, dir: &Path) -> bool {
        std::env::split_paths(&self.path()).any(|d| d == dir)
    }

    /// The official one, unless a test variable says otherwise (debug builds only).
    pub fn from_env(program: Program) -> Self {
        Self::with_vars(program, cfg!(debug_assertions), |name| {
            std::env::var_os(name)
        })
    }

    fn with_vars(
        program: Program,
        tests: bool,
        var: impl Fn(&str) -> Option<std::ffi::OsString>,
    ) -> Self {
        let mut installer = Self::official(program);
        if !tests {
            return installer;
        }
        if let Some(url) = var(&program.test_var("URL")) {
            installer.source = Source::Url(url.to_string_lossy().into_owned());
        }
        if let Some(file) = var(&program.test_var("FILE")) {
            installer.source = Source::File(file.into());
        }
        if let Some(shell) = var(&program.test_var("SHELL")) {
            installer.shell = shell.to_string_lossy().into_owned();
        }
        installer
    }
}

/// How an installation ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Done {
    /// Found: nothing was run.
    Already {
        path: PathBuf,
        version: String,
    },
    Installed {
        path: PathBuf,
        version: String,
    },
}

impl Done {
    /// The sentence that ends the installation, for a human.
    pub fn message(&self, program: Program) -> String {
        let name = program.display_name();
        match self {
            Done::Already { path, version } => t!(
                "install.already",
                name = name,
                path = path.display(),
                version = version
            ),
            Done::Installed { path, version } => t!(
                "install.done",
                name = name,
                path = path.display(),
                version = version
            ),
        }
    }
}

/// What a server needs to install: the installers, and the slot.
pub struct Installs {
    pub claude: Installer,
    pub vibe: Installer,
    pub busy: Busy,
}

impl Default for Installs {
    fn default() -> Self {
        Self {
            claude: Installer::from_env(Program::Claude),
            vibe: Installer::from_env(Program::Vibe),
            busy: Busy::default(),
        }
    }
}

impl Installs {
    pub fn installer(&self, program: Program) -> &Installer {
        match program {
            Program::Claude => &self.claude,
            Program::Vibe => &self.vibe,
        }
    }
}

/// One installation at a time, for a whole server, whatever the program.
#[derive(Default)]
pub struct Busy(Arc<std::sync::Mutex<Option<Program>>>);

/// Held while an installation runs.
pub struct Running(Arc<std::sync::Mutex<Option<Program>>>);

impl Busy {
    pub fn begin(&self, program: Program) -> Option<Running> {
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        slot.is_none().then(|| {
            *slot = Some(program);
            Running(self.0.clone())
        })
    }

    /// The program being installed, if any.
    pub fn running(&self) -> Option<Program> {
        *self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    #[cfg(test)]
    pub fn is_running(&self) -> bool {
        self.running().is_some()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

/// Installs the program, calling `line` with each line the installer writes.
/// Does nothing if it is installed, unless `force`.
pub async fn run(installer: &Installer, force: bool, mut line: impl FnMut(String)) -> Result<Done> {
    if !force && let Some(path) = installer.locate() {
        let version = version(&path).await.unwrap_or_default();
        return Ok(Done::Already { path, version });
    }
    let script = fetch(&installer.source).await?;
    let ran = tokio::time::timeout(TIMEOUT, execute(installer, script, &mut line))
        .await
        .map_err(|_| anyhow::anyhow!(t!("install.timeout")))?;
    // The script of Vibe ends with an error when `~/.local/bin` is not in the
    // `PATH`, once everything is installed: what matters is that it is there.
    if let Err(e) = ran
        && (installer.program != Program::Vibe || installer.locate().is_none())
    {
        return Err(e);
    }
    let path = installer.locate().with_context(|| {
        let dir = installer.local_bin().unwrap_or_default();
        t!(
            "install.not_found",
            program = installer.program.binaries()[0],
            dir = dir.display()
        )
    })?;
    let Some(version) = version(&path).await else {
        bail!(t!("install.no_version", path = path.display()));
    };
    if let Some(dir) = path.parent()
        && !installer.in_path(dir)
    {
        line(t!(
            "install.not_in_path",
            dir = dir.display(),
            program = installer.program.binaries()[0]
        ));
    }
    Ok(Done::Installed { path, version })
}

async fn fetch(source: &Source) -> Result<Vec<u8>> {
    match source {
        Source::File(file) => {
            let script = std::fs::read(file).with_context(|| file.display().to_string())?;
            ensure!(script.len() <= MAX_SCRIPT, t!("install.too_big"));
            Ok(script)
        }
        Source::Url(url) => {
            ensure!(
                url.starts_with("https://"),
                t!("install.https_required", url = url)
            );
            let client = reqwest::Client::builder()
                .user_agent(concat!("veloce/", env!("CARGO_PKG_VERSION")))
                .timeout(Duration::from_secs(60))
                .https_only(true)
                .build()?;
            let mut response = client
                .get(url)
                .send()
                .await
                .and_then(reqwest::Response::error_for_status)
                .with_context(|| t!("install.download_failed", url = url))?;
            let mut body = Vec::new();
            while let Some(chunk) = response.chunk().await? {
                ensure!(
                    body.len() + chunk.len() <= MAX_SCRIPT,
                    t!("install.too_big")
                );
                body.extend_from_slice(&chunk);
            }
            Ok(body)
        }
    }
}

/// A directory whose `sudo` always fails, to put first in the `PATH`.
struct NoSudo(PathBuf);

impl NoSudo {
    fn new() -> Option<Self> {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("veloce-nosudo-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).ok()?;
        let file = dir.join("sudo");
        std::fs::write(
            &file,
            "#!/bin/sh\necho 'sudo is not available here' >&2\nexit 1\n",
        )
        .ok()?;
        #[cfg(unix)]
        std::fs::set_permissions(&file, std::os::unix::fs::PermissionsExt::from_mode(0o755))
            .ok()?;
        Some(Self(dir))
    }
}

impl Drop for NoSudo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

async fn execute(
    installer: &Installer,
    script: Vec<u8>,
    line: &mut impl FnMut(String),
) -> Result<()> {
    let mut command = tokio::process::Command::new(&installer.shell);
    command
        .arg("-s")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("NONINTERACTIVE", "1")
        .env("SUDO_ASKPASS", "/bin/false")
        .env_remove("SUDO_USER")
        .kill_on_drop(true);
    if let Some(home) = installer.home() {
        command.current_dir(&home).env("HOME", home);
    }
    let nosudo = NoSudo::new();
    let old = installer.path();
    let mut paths: Vec<PathBuf> = std::env::split_paths(&old).collect();
    if let Some(nosudo) = &nosudo {
        paths.insert(0, nosudo.0.clone());
    }
    command.env("PATH", std::env::join_paths(paths)?);
    let mut child = command
        .spawn()
        .with_context(|| t!("install.cannot_run", shell = installer.shell))?;
    let mut stdin = child.stdin.take().context("no stdin")?;
    tokio::spawn(async move {
        let _ = stdin.write_all(&script).await;
        // The end of the input: the script is complete.
    });
    let (tx, mut lines) = mpsc::channel::<String>(64);
    if let Some(out) = child.stdout.take() {
        tokio::spawn(pump(out, tx.clone()));
    }
    if let Some(err) = child.stderr.take() {
        tokio::spawn(pump(err, tx.clone()));
    }
    drop(tx);
    while let Some(text) = lines.recv().await {
        line(text);
    }
    let status = child.wait().await?;
    ensure!(status.success(), t!("install.failed", status = status));
    drop(nosudo);
    Ok(())
}

/// Sends what `from` writes, line by line (`\r` ends one too: progress bars).
async fn pump(mut from: impl AsyncRead + Unpin, to: mpsc::Sender<String>) {
    let mut chunk = [0u8; 4096];
    let mut current: Vec<u8> = Vec::new();
    loop {
        let n = match from.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        for &byte in &chunk[..n] {
            if byte == b'\n' || byte == b'\r' {
                if let Some(text) = clean(&std::mem::take(&mut current))
                    && to.send(text).await.is_err()
                {
                    return;
                }
            } else if current.len() < MAX_LINE {
                current.push(byte);
            }
        }
    }
    if let Some(text) = clean(&current) {
        let _ = to.send(text).await;
    }
}

/// A line without colors nor control characters; `None` if nothing is left.
fn clean(bytes: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(bytes);
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            // `ESC [ … letter`
            if chars.peek() == Some(&'[') {
                chars.next();
                for c in chars.by_ref() {
                    if c.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
        } else if c == '\t' || !c.is_control() {
            out.push(c);
        }
    }
    let out = out.trim();
    (!out.is_empty()).then(|| out.to_owned())
}

/// `veloce install claude|vibe [--force]`.
pub fn program(program: Program, force: bool) -> Result<()> {
    let installer = Installer::from_env(program);
    let done = crate::block_on(async {
        println!(
            "{}",
            t!(
                "install.starting",
                name = program.display_name(),
                url = source_label(&installer)
            )
        );
        run(&installer, force, |text| println!("  {text}")).await
    })?;
    println!("{}", done.message(program));
    if matches!(done, Done::Installed { .. }) {
        println!("{}", t!("install.next", login = program.login_name()));
    }
    Ok(())
}

fn source_label(installer: &Installer) -> String {
    match &installer.source {
        Source::Url(url) => url.clone(),
        Source::File(file) => file.display().to_string(),
    }
}

#[cfg(test)]
#[path = "install_tests.rs"]
pub(crate) mod tests;
