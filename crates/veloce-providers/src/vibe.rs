//! Mistral through the installed `vibe-acp` program (Mistral Vibe) and its own
//! sign-in, spoken to over ACP: JSON-RPC, one object per line.
//!
//! veloce never reads, stores or forwards its credentials. Vibe only talks to
//! the model: the tools of [`Request::tools`] reach it through an MCP server of
//! ours (the one of `claude-code`), so that veloce runs them and Vibe executes
//! nothing. When the model calls some, the stream ends with them and the
//! program is kept waiting for their results, which the next request brings.
//!
//! A program and its session are kept from one request to the next, by
//! conversation: Vibe loads about 7 000 tokens of its own prompt at each step,
//! and its subscription is spent by the token. A request that continues the
//! previous one only sends what is new; any other starts a new session with the
//! whole history written out as text.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use async_stream::try_stream;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinSet;
use tokio::time::{Instant, timeout, timeout_at};
use veloce_proto::{
    Allowance, ContentPart, Effort, Message, Reasoning, Role, ToolCall, ToolDef, Usage,
};

use crate::claude_code::{
    Abort, FOLDER_NOTE, TOOL_WAIT, content, die_with_us, escape, results_of, same_history, tail,
    this_program,
};
use crate::claude_mcp::{self, McpCall, NAME as SOCKET, SERVER, Socket};
use crate::{Chunk, ChunkStream, Provider, Request};

/// Variables removed from the environment of `vibe-acp`: with them it would
/// bill an API key instead of using the subscription it is signed in with.
pub const VIBE_HIDDEN_ENV: [&str; 2] = ["MISTRAL_API_KEY", "VIBE_AUTH_MECHANISM"];

/// What veloce asks of Vibe, in `config.toml` of its home: no call to the model
/// that nobody asked for (titles, update checks, telemetry), and no tool of its
/// own, only ours.
const SETTINGS: &str = "enable_update_checks = false\n\
enable_telemetry = false\n\
enabled_tools = [\"veloce_*\"]\n\
\n\
[session_logging]\n\
generate_titles = false\n";

/// How long Vibe waits for one of our tools: as long as veloce does, and a
/// minute more. A server given in `session/new` would get its default minute.
const TOOL_TIMEOUT: Duration = Duration::from_secs(TOOL_WAIT.as_secs() + 60);

/// The `config.toml` of the home: the settings and our MCP server, which is
/// declared here and not in `session/new` to have its own timeouts. It runs in
/// the folder of the program, where the socket is: the path is relative.
///
/// Vibe keeps the tool list of a server for 24 h, under a key made of its
/// config: `--tools` (ignored by the bridge) gives each tool set its own key.
fn config(bridge: &Path, tools: &[crate::ToolDef]) -> String {
    let quote = |text: &str| serde_json::to_string(text).unwrap_or_default();
    format!(
        "{SETTINGS}\n[[mcp_servers]]\nname = {}\ntransport = \"stdio\"\ncommand = {}\n\
         args = [\"mcp-bridge\", \"--socket\", {}, \"--tools\", {}]\nstartup_timeout_sec = 30\n\
         tool_timeout_sec = {}\n",
        quote(SERVER),
        quote(&bridge.to_string_lossy()),
        quote(SOCKET),
        quote(&tools_key(tools)),
        TOOL_TIMEOUT.as_secs(),
    )
}

/// First 16 hex digits of the SHA-256 of the tool set as JSON; the empty set
/// has its own value too.
fn tools_key(tools: &[crate::ToolDef]) -> String {
    use sha2::{Digest, Sha256};
    let json = serde_json::to_vec(tools).unwrap_or_default();
    Sha256::digest(json)
        .iter()
        .take(8)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// One lock by `VIBE_HOME`, held from the write of its `config.toml` to the
/// answer of `session/new`: `vibe-acp` reads the file at its start, and the
/// file is shared by programs with other tool sets.
async fn lock_home(home: &Path) -> tokio::sync::OwnedMutexGuard<()> {
    static LOCKS: Mutex<Vec<(PathBuf, Arc<tokio::sync::Mutex<()>>)>> = Mutex::new(Vec::new());
    let lock = {
        let mut locks = LOCKS.lock().unwrap_or_else(PoisonError::into_inner);
        match locks.iter().find(|(path, _)| path == home) {
            Some((_, lock)) => lock.clone(),
            None => {
                let lock = Arc::new(tokio::sync::Mutex::new(()));
                locks.push((home.to_owned(), lock.clone()));
                lock
            }
        }
    };
    lock.lock_owned().await
}

/// Longest silence accepted from the program.
const IDLE: Duration = Duration::from_secs(300);
/// How long a program without a request is kept.
const KEEP: Duration = Duration::from_secs(30 * 60);
/// Programs alive at once; the oldest is stopped for a new one.
const MAX_LIVE: usize = 4;
/// Silence after a tool call that tells there are no more coming with it.
const QUIET: Duration = Duration::from_millis(300);
/// Name of our tools for Vibe: `mcp_<server>.<tool>`.
const TOOL_PREFIX: &str = "mcp_veloce.";

/// Failures of the `vibe-acp` program.
#[derive(Debug, thiserror::Error)]
pub enum VibeError {
    #[error("{}", veloce_i18n::t!("vibe.missing", command = .0))]
    Missing(String),
    #[error("{}", veloce_i18n::t!("vibe.not_signed_in", detail = .0))]
    NotSignedIn(String),
    /// Allowance of the Vibe subscription used up. Never tried again.
    #[error("{}", veloce_i18n::t!("vibe.limit", detail = .0))]
    Limit(String),
    #[error("{}", veloce_i18n::t!("vibe.failed", detail = .0))]
    Failed(String),
    #[error("{}", veloce_i18n::t!("vibe.exited", status = .status, detail = .detail))]
    Exited { status: String, detail: String },
    #[error("{}", veloce_i18n::t!("vibe.silent", seconds = IDLE.as_secs()))]
    Silent,
    #[error("{}", veloce_i18n::t!("vibe.io", error = .0))]
    Io(#[from] std::io::Error),
}

/// `$XDG_CONFIG_HOME/veloce/mistral-vibe`, else `~/.config/veloce/mistral-vibe`:
/// the `VIBE_HOME` of the program, where its tokens are.
pub fn default_home() -> PathBuf {
    let var = |name| std::env::var_os(name).filter(|v| !v.is_empty());
    let base = var("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| var("HOME").map(|home| PathBuf::from(home).join(".config")))
        .unwrap_or_else(|| PathBuf::from(".config"));
    base.join("veloce").join("mistral-vibe")
}

/// Models the provider offers, from its own listing. `vibe-acp` has no
/// listing command (`vibe-acp --help` and `vibe config`, 22/12/2026, Vibe
/// 3.2.7): it announces them in the `configOptions` of its ACP `session/new`,
/// a `model` select listing the catalog's aliases. Spawning one program for
/// that creates a session and asks nothing of the model; the program is
/// dropped as soon as the answer arrives. Without sign-in the call fails, and
/// the caller keeps its fallback list.
pub async fn list_models(
    program: &str,
    home: &Path,
    workdir: &Path,
) -> Result<Vec<String>, VibeError> {
    let _home = lock_home(home).await;
    let dir = WorkDir::create(workdir)?;
    let mut command = Command::new(program);
    command
        .current_dir(&dir.0)
        .env("VIBE_HOME", home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    die_with_us(&mut command);
    for name in VIBE_HIDDEN_ENV {
        command.env_remove(name);
    }
    let mut child = command.spawn().map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => VibeError::Missing(program.to_owned()),
        _ => VibeError::Io(e),
    })?;
    let (Some(mut out), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        return Err(VibeError::Io(std::io::ErrorKind::BrokenPipe.into()));
    };
    let mut lines = BufReader::new(stdout).lines();
    let capabilities = json!({"fs": {"readTextFile": false, "writeTextFile": false},
                              "terminal": false});
    rpc(
        &mut out,
        &mut lines,
        1,
        "initialize",
        json!({
            "protocolVersion": 1,
            "clientCapabilities": capabilities,
            "clientInfo": {"name": "veloce", "version": env!("CARGO_PKG_VERSION")},
        }),
    )
    .await?;
    let created = rpc(
        &mut out,
        &mut lines,
        2,
        "session/new",
        json!({"cwd": dir.0, "mcpServers": []}),
    )
    .await?;
    Ok(models_of(&created))
}

/// A request on the ACP stream and its answer, other messages skipped.
async fn rpc(
    out: &mut tokio::process::ChildStdin,
    lines: &mut tokio::io::Lines<BufReader<tokio::process::ChildStdout>>,
    id: u64,
    method: &str,
    params: Value,
) -> Result<Value, VibeError> {
    let message = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
    out.write_all(format!("{message}\n").as_bytes()).await?;
    out.flush().await?;
    let deadline = Instant::now() + IDLE;
    loop {
        let line = timeout_at(deadline, lines.next_line())
            .await
            .map_err(|_| VibeError::Silent)??;
        let Some(line) = line else {
            return Err(VibeError::Failed("the program closed".into()));
        };
        let Ok(answer) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if answer["id"].as_u64() != Some(id) {
            continue;
        }
        return answer
            .get("error")
            .filter(|error| !error.is_null())
            .map_or_else(
                || Ok(answer["result"].clone()),
                |error| Err(classify(error)),
            );
    }
}

/// The model aliases a `session/new` answer announces: the `model` select of
/// its `configOptions`, whose groups (if any) hold choices too.
fn models_of(answer: &Value) -> Vec<String> {
    let choices = answer["configOptions"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|option| option["id"] == "model" || option["category"] == "model")
        .and_then(|option| option["options"].as_array());
    let mut models = Vec::new();
    for choice in choices.into_iter().flatten() {
        match choice["value"].as_str() {
            Some(value) => models.push(value.to_owned()),
            None => models.extend(
                choice["options"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|inner| inner["value"].as_str().map(str::to_owned)),
            ),
        }
    }
    models
}

pub struct MistralVibe {
    command: String,
    /// Private folders of the programs, one by program.
    workdir: PathBuf,
    /// `VIBE_HOME` of the programs.
    home: PathBuf,
    /// Program whose `mcp-bridge` command `vibe-acp` starts.
    bridge: PathBuf,
    park_for: Duration,
    keep_for: Duration,
    /// Programs kept for a request: waiting for tool results, or for the next
    /// message of their conversation. Dropping the provider kills them.
    lives: Arc<Mutex<Vec<Live>>>,
}

impl MistralVibe {
    /// `workdir` holds the private empty folders of the programs.
    pub fn new(command: &str, workdir: PathBuf) -> Self {
        Self {
            command: command.to_owned(),
            workdir,
            home: default_home(),
            bridge: this_program().unwrap_or_else(|_| "veloce".into()),
            park_for: TOOL_WAIT,
            keep_for: KEEP,
            lives: Arc::default(),
        }
    }

    /// Another `VIBE_HOME` than the default one.
    pub fn with_home(mut self, home: PathBuf) -> Self {
        self.home = home;
        self
    }

    /// Another program than the current one for `mcp-bridge`.
    pub fn with_bridge(mut self, program: PathBuf) -> Self {
        self.bridge = program;
        self
    }

    /// How long a program waits for the results of its tool calls.
    pub fn with_tool_wait(mut self, wait: Duration) -> Self {
        self.park_for = wait;
        self
    }

    /// How long a program waits for the next message of its conversation.
    pub fn with_keep(mut self, keep: Duration) -> Self {
        self.keep_for = keep;
        self
    }
}

impl MistralVibe {
    /// How much of the Vibe subscription is used, read without any call to the
    /// model: `/usage` is a command that Vibe answers itself. A program of its
    /// own runs for it (same home, `config.toml` and private folder), and is
    /// killed after. `None` when the answer is not a reading (not signed in,
    /// not a Vibe plan…). It sets nothing and sends nothing else.
    pub async fn allowance(&self) -> Result<Option<Allowance>, VibeError> {
        let mut proc = {
            let _home = lock_home(&self.home).await;
            let mut proc = Proc::spawn(
                &self.command,
                &self.workdir,
                &self.home,
                &self.bridge,
                Vec::new(),
            )
            .await?;
            proc.handshake().await?;
            proc
        };
        proc.ask(vec![text_block("/usage".into())]);
        let asked = proc.next_id;
        let deadline = Instant::now() + IDLE;
        let mut said = String::new();
        loop {
            match proc.next(deadline).await? {
                None => return Err(VibeError::Silent),
                Some(Incoming::Update(update)) => {
                    if update["sessionUpdate"] == "agent_message_chunk"
                        && let Some(text) = update["content"]["text"].as_str()
                    {
                        said.push_str(text);
                    }
                }
                Some(Incoming::Response(id, answer)) if id == asked => {
                    answer.map_err(|e| classify(&e))?;
                    return Ok(parse_allowance(&said));
                }
                Some(Incoming::Closed) => return Err(proc.exited().await),
                Some(_) => {}
            }
        }
    }
}

/// `Vibe plan: 12% used, resets on 22 Jan 2027. Pay-as-you-go is on: …`.
fn parse_allowance(text: &str) -> Option<Allowance> {
    let rest = text.trim().strip_prefix("Vibe plan: ")?;
    let (used, rest) = rest.split_once("% used")?;
    let used: u32 = used.trim().parse().ok()?;
    let resets = rest
        .strip_prefix(", resets on ")
        .and_then(|r| r.split_once('.'))
        .map(|(day, _)| day.trim())
        .filter(|day| !day.is_empty() && day.len() <= 20)
        .map(str::to_owned);
    Some(Allowance {
        used_percent: u8::try_from(used).unwrap_or(u8::MAX),
        resets,
        pay_as_you_go: rest.contains("Pay-as-you-go is on"),
    })
}

/// How `Request::reasoning` is told to Vibe. Without a level, the cheapest.
fn thinking_of(level: Option<Effort>) -> &'static str {
    match level {
        None | Some(Effort::Off | Effort::Low) => "low",
        Some(Effort::Medium | Effort::High) => "high",
        Some(Effort::Max) => "max",
    }
}

/// Writes the settings of veloce in `VIBE_HOME`, if they are not there as they
/// are. A bridge program that moved changes them.
/// The sign-in files next to it are never touched.
fn write_config(home: &Path, config: &str) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(home)?;
    let path = home.join("config.toml");
    if std::fs::read_to_string(&path).is_ok_and(|current| current == config) {
        return Ok(());
    }
    // Written aside, then renamed: never a half file for a program starting.
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let aside = home.join(format!(
        ".config.toml.{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&aside)
        .and_then(|mut file| {
            file.write_all(config.as_bytes())?;
            file.sync_all()
        })
        .and_then(|()| std::fs::set_permissions(&aside, std::fs::Permissions::from_mode(0o600)))
        .and_then(|()| std::fs::rename(&aside, &path));
    if written.is_err() {
        let _ = std::fs::remove_file(&aside);
    }
    written
}

/// Writes the `config.toml` of veloce in `home`, as the provider does before
/// each start: `veloce login` runs `vibe --setup` with it.
pub fn prepare_home(home: &Path) -> std::io::Result<()> {
    let bridge = this_program().unwrap_or_else(|_| "veloce".into());
    write_config(home, &config(&bridge, &[]))
}

/// A private empty folder for one program. Removed on drop.
pub(crate) struct WorkDir(pub(crate) PathBuf);

impl WorkDir {
    pub(crate) fn create(parent: &Path) -> std::io::Result<Self> {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(parent)?;
        std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700))?;
        let dir = parent.join(format!(
            "{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        // Not recursive: an existing folder fails.
        std::fs::DirBuilder::new().mode(0o700).create(&dir)?;
        Ok(Self(dir))
    }
}

impl Drop for WorkDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A tool call of Vibe as it announced it, to give its id to the MCP call.
struct Announced {
    id: String,
    /// `mcp_veloce.read`, or the name of an internal tool.
    tool: String,
    input: Value,
    taken: bool,
}

/// What a running program says.
enum Incoming {
    /// `update` of a `session/update`.
    Update(Value),
    Response(u64, Result<Value, Value>),
    Call(McpCall),
    Closed,
}

/// A running `vibe-acp` with its session. Dropping it kills the program and
/// stops its tasks.
struct Proc {
    child: Child,
    out: mpsc::UnboundedSender<String>,
    lines: mpsc::UnboundedReceiver<String>,
    /// Taken once read: a receiver read again after its value panics.
    errors: Option<oneshot::Receiver<String>>,
    /// The end of what it said on its error output, once it is over.
    detail: String,
    /// Calls received by the MCP server; closed without tools.
    calls: mpsc::UnboundedReceiver<McpCall>,
    /// Calls whose result has not come yet. Their `tool_use_id` is their id.
    waiting: Vec<McpCall>,
    session: String,
    next_id: u64,
    /// The `session/prompt` still unanswered.
    prompt: Option<u64>,
    announced: Vec<Announced>,
    generated: u64,
    _tasks: JoinSet<()>,
    _dir: WorkDir,
}

/// The message of a JSON-RPC error and what it carries, to read.
fn error_text(error: &Value) -> String {
    let message = error["message"].as_str().unwrap_or_default();
    match &error["data"] {
        Value::Null => message.to_owned(),
        Value::String(data) => format!("{message} {data}"),
        data => format!("{message} {data}"),
    }
}

/// What a failure of the program is: a sign-in to redo, an allowance used up,
/// or any other.
fn classify(error: &Value) -> VibeError {
    let detail: String = error_text(error).chars().take(500).collect();
    let text = detail.to_lowercase();
    let code = error["code"].as_i64().unwrap_or(0);
    let has = |words: &[&str]| words.iter().any(|w| text.contains(w));
    // "402" on its own, not in "140200 tokens".
    let says = |code: &str| text.split(|c: char| !c.is_ascii_digit()).any(|n| n == code);
    if matches!(code, 402 | 429)
        || says("402")
        || says("429")
        || has(&[
            "usage limit",
            "quota",
            "pauses at 100%",
            "rate limit",
            "payment required",
            "too many requests",
        ])
    {
        VibeError::Limit(detail)
    } else if code == 401
        || says("401")
        || has(&[
            "unauthorized",
            "unauthenticated",
            "not signed in",
            "not logged in",
            "authentication required",
            "auth_required",
            "no token",
            "no tokens",
        ])
    {
        VibeError::NotSignedIn(detail)
    } else {
        VibeError::Failed(detail)
    }
}

impl Proc {
    async fn start(
        program: &str,
        workdir: &Path,
        home: &Path,
        bridge: &Path,
        request: &Request,
        thinking: &str,
    ) -> Result<Self, VibeError> {
        // Held until `session/new` is answered (`open` goes a little further).
        let _home = lock_home(home).await;
        let mut proc = Self::spawn(program, workdir, home, bridge, request.tools.clone()).await?;
        proc.open(request, thinking).await?;
        Ok(proc)
    }

    /// Starts the program, with its folder, its tools server and its `config.toml`.
    async fn spawn(
        program: &str,
        workdir: &Path,
        home: &Path,
        bridge: &Path,
        tools: Vec<crate::ToolDef>,
    ) -> Result<Self, VibeError> {
        write_config(home, &config(bridge, &tools))?;
        let dir = WorkDir::create(workdir)?;
        let mut tasks = JoinSet::new();
        let (sender, calls) = mpsc::unbounded_channel();
        // Always there, even without tools (an empty list): the server of the
        // config would else fail to start, and Vibe wait for it.
        let (socket, listener) = Socket::bind_in(&dir.0)?;
        tasks.spawn(claude_mcp::serve_many(socket, listener, tools, sender));
        let mut command = Command::new(program);
        command
            .current_dir(&dir.0)
            .env("VIBE_HOME", home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        die_with_us(&mut command);
        for name in VIBE_HIDDEN_ENV {
            command.env_remove(name);
        }
        let mut child = command.spawn().map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => VibeError::Missing(program.to_owned()),
            _ => VibeError::Io(e),
        })?;
        let (Some(mut stdin), Some(stdout), Some(mut stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            return Err(VibeError::Io(std::io::ErrorKind::BrokenPipe.into()));
        };
        // All on their own task, so that no full pipe blocks the program.
        // A failed write shows up as the exit of the program.
        let (out, mut queue) = mpsc::unbounded_channel::<String>();
        tasks.spawn(async move {
            while let Some(line) = queue.recv().await {
                if stdin.write_all(line.as_bytes()).await.is_err() {
                    break;
                }
            }
        });
        let (sender, lines) = mpsc::unbounded_channel();
        tasks.spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        let (sender, errors) = oneshot::channel();
        tasks.spawn(async move {
            let mut bytes = Vec::new();
            let _ = stderr.read_to_end(&mut bytes).await;
            let _ = sender.send(String::from_utf8_lossy(&bytes).trim().to_owned());
        });
        Ok(Self {
            child,
            out,
            lines,
            errors: Some(errors),
            detail: String::new(),
            calls,
            waiting: Vec::new(),
            session: String::new(),
            next_id: 0,
            prompt: None,
            announced: Vec::new(),
            generated: 0,
            _tasks: tasks,
            _dir: dir,
        })
    }

    /// Initializes the program and opens the session, asking for nothing that
    /// costs a call to the model.
    async fn open(&mut self, request: &Request, thinking: &str) -> Result<(), VibeError> {
        self.handshake().await?;
        let session = self.session.clone();
        // Asks before every tool, which `route` then answers.
        self.call(
            "session/set_mode",
            json!({"sessionId": session, "modeId": "ask"}),
        )
        .await?;
        self.call(
            "session/set_config_option",
            json!({"sessionId": session, "configId": "model", "value": request.model}),
        )
        .await?;
        self.set_thinking(thinking).await;
        Ok(())
    }

    /// `initialize` and `session/new`.
    async fn handshake(&mut self) -> Result<(), VibeError> {
        let capabilities = json!({"fs": {"readTextFile": false, "writeTextFile": false},
                                  "terminal": false});
        self.call(
            "initialize",
            json!({
                "protocolVersion": 1,
                "clientCapabilities": capabilities,
                "clientInfo": {"name": "veloce", "version": env!("CARGO_PKG_VERSION")},
            }),
        )
        .await?;
        let cwd = self._dir.0.clone();
        let created = self
            .call("session/new", json!({"cwd": cwd, "mcpServers": []}))
            .await?;
        self.session = created["sessionId"]
            .as_str()
            .ok_or_else(|| VibeError::Failed("no session".into()))?
            .to_owned();
        Ok(())
    }

    /// A level the model does not have is not worth failing a request: Vibe
    /// keeps its own.
    async fn set_thinking(&mut self, level: &str) {
        let session = self.session.clone();
        let _ = self
            .call(
                "session/set_config_option",
                json!({"sessionId": session, "configId": "thinking", "value": level}),
            )
            .await;
    }

    fn send(&self, message: &Value) {
        let _ = self.out.send(format!("{message}\n"));
    }

    /// A request and its answer.
    async fn call(&mut self, method: &str, params: Value) -> Result<Value, VibeError> {
        self.next_id += 1;
        let id = self.next_id;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        let deadline = Instant::now() + IDLE;
        loop {
            match self.next(deadline).await? {
                None => return Err(VibeError::Silent),
                Some(Incoming::Response(got, answer)) if got == id => {
                    return answer.map_err(|e| classify(&e));
                }
                Some(Incoming::Closed) => return Err(self.exited().await),
                Some(_) => {}
            }
        }
    }

    /// Asks the model something. The answer comes with [`Incoming::Response`].
    fn ask(&mut self, blocks: Vec<Value>) {
        self.next_id += 1;
        let id = self.next_id;
        self.prompt = Some(id);
        self.send(
            &json!({"jsonrpc": "2.0", "id": id, "method": "session/prompt",
            "params": {"sessionId": self.session, "prompt": blocks}}),
        );
    }

    /// The next thing the program says or asks of us; None at `deadline`.
    async fn next(&mut self, deadline: Instant) -> Result<Option<Incoming>, VibeError> {
        enum Item {
            Call(McpCall),
            Line(Option<String>),
        }
        loop {
            let item = timeout_at(deadline, async {
                tokio::select! {
                    biased;
                    Some(call) = self.calls.recv() => Item::Call(call),
                    line = self.lines.recv() => Item::Line(line),
                }
            })
            .await;
            match item {
                Err(_) => return Ok(None),
                Ok(Item::Call(call)) => return Ok(Some(Incoming::Call(call))),
                Ok(Item::Line(None)) => return Ok(Some(Incoming::Closed)),
                Ok(Item::Line(Some(line))) => {
                    let Ok(message) = serde_json::from_str::<Value>(&line) else {
                        continue;
                    };
                    if let Some(incoming) = self.route(message) {
                        return Ok(Some(incoming));
                    }
                }
            }
        }
    }

    /// Answers the requests of the program; gives back the rest.
    fn route(&mut self, mut message: Value) -> Option<Incoming> {
        let id = message["id"].take();
        let method = message["method"].as_str().map(str::to_owned);
        let mut params = message["params"].take();
        match (method.as_deref(), id.is_null()) {
            (Some("session/request_permission"), false) => {
                let name = params["toolCall"]["toolCallId"]
                    .as_str()
                    .and_then(|id| self.announced.iter().find(|a| a.id == id))
                    .map(|a| a.tool.as_str());
                // Ours, and nothing else: whatever Vibe has of its own is refused.
                let allowed = name.is_some_and(|name| name.starts_with(TOOL_PREFIX));
                let option = if allowed { "allow_once" } else { "reject_once" };
                let outcome = json!({"outcome": {"outcome": "selected", "optionId": option}});
                self.send(&json!({"jsonrpc": "2.0", "id": id, "result": outcome}));
                None
            }
            (Some(_), false) => {
                let error = json!({"code": -32601, "message": "method not found"});
                self.send(&json!({"jsonrpc": "2.0", "id": id, "error": error}));
                None
            }
            (Some("session/update"), true) => {
                let update = params["update"].take();
                self.announce(&update);
                Some(Incoming::Update(update))
            }
            (Some(_), true) => None,
            (None, false) => {
                let answer = match message["error"].take() {
                    Value::Null => Ok(message["result"].take()),
                    error => Err(error),
                };
                Some(Incoming::Response(id.as_u64()?, answer))
            }
            (None, true) => None,
        }
    }

    /// Keeps what a `tool_call` says of itself: the permission that follows
    /// does not name the tool.
    fn announce(&mut self, update: &Value) {
        if !matches!(
            update["sessionUpdate"].as_str(),
            Some("tool_call" | "tool_call_update")
        ) {
            return;
        }
        let Some(id) = update["toolCallId"].as_str() else {
            return;
        };
        let tool = update["_meta"]["tool_name"].as_str();
        let input = update.get("rawInput").filter(|v| !v.is_null());
        match self.announced.iter_mut().find(|a| a.id == id) {
            Some(known) => {
                if let Some(input) = input {
                    known.input = input.clone();
                }
            }
            None => {
                if let Some(tool) = tool {
                    self.announced.push(Announced {
                        id: id.to_owned(),
                        tool: tool.to_owned(),
                        input: input.cloned().unwrap_or(Value::Null),
                        taken: false,
                    });
                }
            }
        }
    }

    /// The id of the ACP call that this call of ours carries out, else a new one.
    fn id_of(&mut self, call: &McpCall) -> String {
        let tool = format!("{TOOL_PREFIX}{}", call.name);
        let same = |a: &Announced, with_input: bool| {
            !a.taken && a.tool == tool && (!with_input || a.input == call.arguments)
        };
        let at = self
            .announced
            .iter()
            .position(|a| same(a, true))
            .or_else(|| self.announced.iter().position(|a| same(a, false)));
        match at {
            Some(at) => {
                self.announced[at].taken = true;
                self.announced[at].id.clone()
            }
            None => {
                self.generated += 1;
                format!("vibe-{}-{}", std::process::id(), self.generated)
            }
        }
    }

    /// Gives each waiting call its result.
    fn answer(&mut self, results: Vec<(ToolCall, String, bool)>) {
        for (asked, content, is_error) in results {
            if let Some(at) = self
                .waiting
                .iter()
                .position(|c| c.tool_use_id.as_deref() == Some(asked.id.as_str()))
            {
                self.waiting.remove(at).answer(&content, is_error);
            }
        }
    }

    /// Whether it is still there to be asked: running, and its tools connected.
    fn alive(&mut self, tools: bool) -> bool {
        matches!(self.child.try_wait(), Ok(None)) && !(tools && self.calls.is_closed())
    }

    /// Why the program ended without an answer.
    async fn exited(&mut self) -> VibeError {
        let status = match self.child.wait().await {
            Ok(status) => status,
            Err(e) => return VibeError::Io(e),
        };
        // A process left behind by the program could keep the pipe open.
        if let Some(errors) = self.errors.take()
            && let Ok(Ok(text)) = timeout(Duration::from_secs(2), errors).await
        {
            self.detail = tail(&text, 500);
        }
        VibeError::Exited {
            status: status.to_string(),
            detail: self.detail.clone(),
        }
    }
}

/// A program kept for a request, with what it was asked.
struct Live {
    id: u64,
    /// Conversation it belongs to.
    key: Option<String>,
    /// The request it answered: its whole history, system, tools and model.
    request: Request,
    /// What it said, to compare with the history that comes back.
    reply: String,
    /// The calls it waits the results of; None between two messages.
    waiting: Option<Vec<ToolCall>>,
    thinking: &'static str,
    proc: Proc,
    _expiry: Abort,
}

fn lock(lives: &Mutex<Vec<Live>>) -> MutexGuard<'_, Vec<Live>> {
    lives.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Keeps a program for `wait`. Makes room first: the oldest ones are stopped.
fn keep(lives: &Arc<Mutex<Vec<Live>>>, wait: Duration, made: impl FnOnce(Abort, u64) -> Live) {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let map: Weak<_> = Arc::downgrade(lives);
    let expiry = tokio::spawn(async move {
        tokio::time::sleep(wait).await;
        if let Some(map) = map.upgrade() {
            lock(&map).retain(|l| l.id != id);
        }
    });
    let live = made(Abort(expiry.abort_handle()), id);
    let mut list = lock(lives);
    list.push(live);
    while list.len() > MAX_LIVE {
        list.remove(0);
    }
}

/// What a request takes up of a kept program.
enum Taken {
    /// Its tool calls get their results, and it goes on with its prompt.
    Resume(Proc, Vec<(ToolCall, String, bool)>),
    /// A new message of the conversation, from this index; the level it
    /// thought at before.
    Extend(Proc, usize, &'static str),
}

/// The text of an assistant message.
fn said(message: &Message) -> String {
    message
        .content
        .iter()
        .filter_map(|p| match p {
            ContentPart::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

/// [`same_history`] once the turn is over: the message its notes were added to
/// may be followed by the calls of the turn and their results.
fn same_turns(old: &[Message], new: &[Message]) -> bool {
    let asked = old.iter().rposition(|m| m.role == Role::User);
    let end = asked.map_or(0, |i| i + 1);
    old.len() == new.len() && same_history(&old[..end], &new[..end]) && old[end..] == new[end..]
}

/// Where the new messages of `request` start, if it goes on from the one a
/// program answered: same setup, the history it was given, its reply, then
/// something new.
fn extension(live: &Live, request: &Request) -> Option<usize> {
    let old = &live.request;
    let seen = old.messages.len();
    let reply = request.messages.get(seen)?;
    if old.model != request.model
        || old.system != request.system
        || old.tools != request.tools
        || request.messages.len() <= seen + 1
        || !same_turns(&old.messages, &request.messages[..seen])
        || reply.role != Role::Assistant
        || reply
            .content
            .iter()
            .any(|p| matches!(p, ContentPart::ToolCall(_)))
        || said(reply).trim() != live.reply.trim()
    {
        return None;
    }
    Some(seen + 1)
}

/// Takes the program that `request` goes on with. A program with the same setup
/// whose conversation went another way is of no use any more: it is stopped.
fn take(lives: &Mutex<Vec<Live>>, request: &Request) -> Option<Taken> {
    let tools = !request.tools.is_empty();
    let answered: Vec<&str> = request
        .messages
        .last()?
        .content
        .iter()
        .filter_map(|p| match p {
            ContentPart::ToolResult { call_id, .. } => Some(call_id.as_str()),
            _ => None,
        })
        .collect();
    let mut list = lock(lives);
    let mine = |l: &Live| {
        l.waiting
            .iter()
            .flatten()
            .any(|c| answered.contains(&c.id.as_str()))
    };
    while let Some(i) = list.iter().position(mine) {
        let mut found = list.remove(i);
        let calls = found.waiting.take().unwrap_or_default();
        let Some(results) = results_of(&found.request, &calls, request) else {
            continue;
        };
        if found.proc.alive(tools) {
            return Some(Taken::Resume(found.proc, results));
        }
    }
    let key = request.session.as_ref()?;
    // Only a program with this very setup is of no use when the history went
    // another way; one with another setup (the thoughts of a bot) is another
    // use of the conversation, which comes back.
    let mut i = 0;
    while i < list.len() {
        let l = &list[i];
        if l.key.as_ref() != Some(key)
            || l.request.model != request.model
            || l.request.system != request.system
            || l.request.tools != request.tools
        {
            i += 1;
            continue;
        }
        let mut found = list.remove(i);
        if found.waiting.is_none()
            && let Some(from) = extension(&found, request)
            && found.proc.alive(tools)
        {
            return Some(Taken::Extend(found.proc, from, found.thinking));
        }
    }
    None
}

/// Vibe hides MCP tools behind its tool search, and its prompt speaks of its
/// own tools (`bash`…), which are off: a small model then calls `bash` and is
/// denied. The note names the real ones.
fn tools_note(tools: &[ToolDef]) -> String {
    let names: Vec<String> = tools.iter().map(|t| format!("veloce_{}", t.name)).collect();
    format!(
        "\n\nYour only tools are: {}. Find them with `search_tool_functions` before the \
first call. Vibe's own tools (bash, read_file, write_file, grep…) are disabled: never call them.",
        names.join(", ")
    )
}

fn text_block(text: String) -> Value {
    json!({"type": "text", "text": text})
}

/// What is sent in a prompt: the system prompt of veloce if the session is new,
/// then the messages from `from`, as ACP content blocks.
fn prompt_of(request: &Request, from: usize) -> Vec<Value> {
    let mut blocks = Vec::new();
    if from == 0 {
        // Vibe has its own system prompt: ours is a first message.
        let mut system = request.system.clone();
        if !request.tools.is_empty() {
            system.push_str(FOLDER_NOTE);
            system.push_str(&tools_note(&request.tools));
        }
        if !system.trim().is_empty() {
            // Not an entry of the history: another name for the element.
            blocks.push(text_block(format!(
                "<veloce_:system>\n{}\n</veloce_:system>",
                escape(&system)
            )));
        }
    }
    for block in content(&request.messages[from..]) {
        blocks.push(match block["source"]["data"].as_str() {
            Some(data) if block["type"] == "image" => json!({
                "type": "image",
                "data": data,
                "mimeType": block["source"]["media_type"],
            }),
            _ => block,
        });
    }
    if blocks.is_empty() {
        blocks.push(text_block("(empty message)".into()));
    }
    blocks
}

fn usage_of(result: &Value) -> Usage {
    let count = |name: &str| result["usage"][name].as_u64().unwrap_or(0);
    Usage {
        // The cache is already counted in the input.
        input_tokens: count("inputTokens"),
        output_tokens: count("outputTokens"),
        cache_read_tokens: count("cachedReadTokens"),
        cache_write_tokens: 0,
    }
}

impl Provider for MistralVibe {
    fn stream(&self, request: Request) -> ChunkStream {
        let (program, workdir, home) = (
            self.command.clone(),
            self.workdir.clone(),
            self.home.clone(),
        );
        let (bridge, park_for, keep_for) = (self.bridge.clone(), self.park_for, self.keep_for);
        let lives = self.lives.clone();
        let thinking = thinking_of(request.reasoning);
        crate::imitation::guard(Box::pin(try_stream! {
            let mut taken = take(&lives, &request);
            'run: loop {
                let reused = taken.is_some();
                let mut proc = match taken.take() {
                    Some(Taken::Resume(mut proc, results)) => {
                        proc.answer(results);
                        proc
                    }
                    Some(Taken::Extend(mut proc, from, before)) => {
                        if before != thinking {
                            proc.set_thinking(thinking).await;
                        }
                        proc.ask(prompt_of(&request, from));
                        proc
                    }
                    None => {
                        // Room for it: the oldest of the kept ones goes.
                        {
                            let mut list = lock(&lives);
                            while list.len() >= MAX_LIVE {
                                list.remove(0);
                            }
                        }
                        let mut proc =
                            Proc::start(&program, &workdir, &home, &bridge, &request, thinking)
                                .await?;
                        proc.ask(prompt_of(&request, 0));
                        proc
                    }
                };
                let mut said = String::new();
                let mut thought = String::new();
                // Still where it was left: nothing came from it yet.
                let mut silent = reused;
                let mut quiet: Option<Instant> = None;
                let mut deadline = Instant::now() + IDLE;
                loop {
                    let wake = quiet.map_or(deadline, |q| q.min(deadline));
                    let Some(incoming) = proc.next(wake).await? else {
                        if quiet.is_some_and(|q| Instant::now() >= q) {
                            // No more calls come with these.
                            if !thought.is_empty() {
                                yield Chunk::Reasoning(Reasoning {
                                    text: std::mem::take(&mut thought),
                                    ..Reasoning::default()
                                });
                            }
                            let calls: Vec<ToolCall> = proc
                                .waiting
                                .iter()
                                .map(|c| ToolCall {
                                    id: c.tool_use_id.clone().unwrap_or_default(),
                                    name: c.name.clone(),
                                    arguments: c.arguments.clone(),
                                })
                                .collect();
                            for call in &calls {
                                yield Chunk::ToolCall(call.clone());
                            }
                            // Kept before `Done`, after which nobody polls.
                            keep(&lives, park_for, |expiry, id| Live {
                                id,
                                key: request.session.clone(),
                                request: request.clone(),
                                reply: said.clone(),
                                waiting: Some(calls),
                                thinking,
                                proc,
                                _expiry: expiry,
                            });
                            yield Chunk::Done {
                                usage: Usage::default(),
                                stop_reason: Some("tool_use".into()),
                            };
                            return;
                        }
                        Err(VibeError::Silent)?;
                        return;
                    };
                    match incoming {
                        Incoming::Call(mut call) => {
                            silent = false;
                            call.tool_use_id = Some(proc.id_of(&call));
                            proc.waiting.push(call);
                            quiet = Some(Instant::now() + QUIET);
                            deadline = Instant::now() + IDLE;
                        }
                        Incoming::Update(update) => {
                            silent = false;
                            deadline = Instant::now() + IDLE;
                            let text = update["content"]["text"].as_str().unwrap_or_default();
                            match update["sessionUpdate"].as_str() {
                                Some("agent_message_chunk") if !text.is_empty() => {
                                    if !thought.is_empty() {
                                        yield Chunk::Reasoning(Reasoning {
                                            text: std::mem::take(&mut thought),
                                            ..Reasoning::default()
                                        });
                                    }
                                    said.push_str(text);
                                    yield Chunk::Text(text.to_owned());
                                }
                                Some("agent_thought_chunk") if !text.is_empty() => {
                                    thought.push_str(text);
                                    yield Chunk::ReasoningDelta(text.to_owned());
                                }
                                _ => {}
                            }
                        }
                        Incoming::Response(id, answer) if Some(id) == proc.prompt => {
                            let result = answer.map_err(|e| classify(&e))?;
                            if !thought.is_empty() {
                                yield Chunk::Reasoning(Reasoning {
                                    text: std::mem::take(&mut thought),
                                    ..Reasoning::default()
                                });
                            }
                            let usage = usage_of(&result);
                            let stop_reason = result["stopReason"].as_str().map(str::to_owned);
                            proc.prompt = None;
                            // Between two messages of a conversation it is kept;
                            // without one, nobody could come back for it.
                            if request.session.is_some() {
                                keep(&lives, keep_for, |expiry, id| Live {
                                    id,
                                    key: request.session.clone(),
                                    request: request.clone(),
                                    reply: said.clone(),
                                    waiting: None,
                                    thinking,
                                    proc,
                                    _expiry: expiry,
                                });
                            }
                            yield Chunk::Done { usage, stop_reason };
                            return;
                        }
                        Incoming::Response(..) => {}
                        Incoming::Closed => {
                            // Lost while it was waiting: the history replaces it.
                            if silent {
                                continue 'run;
                            }
                            Err(proc.exited().await)?;
                            return;
                        }
                    }
                }
            }
        }))
    }

    fn end_turn(&self, call_ids: &[String]) {
        lock(&self.lives).retain(|l| !l.waiting.iter().flatten().any(|c| call_ids.contains(&c.id)));
    }

    fn manages_context(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool(name: &str) -> crate::ToolDef {
        crate::ToolDef {
            name: name.into(),
            description: String::new(),
            schema: json!({}),
        }
    }

    fn args_of(tools: &[crate::ToolDef]) -> String {
        let text = config(Path::new("/bin/veloce"), tools);
        let line = text.lines().find(|l| l.starts_with("args = ")).unwrap();
        line.to_owned()
    }

    #[test]
    fn each_tool_set_has_its_own_fingerprint() {
        let shell = [tool("shell")];
        let both = [tool("shell"), tool("read")];
        assert_ne!(args_of(&shell), args_of(&both));
        assert_ne!(args_of(&[]), args_of(&shell));
        assert_eq!(args_of(&shell), args_of(&[tool("shell")]));
        assert!(args_of(&[]).contains("\"--tools\", \""));
        assert_eq!(tools_key(&[]).len(), 16);
        assert!(tools_key(&both).bytes().all(|b| b.is_ascii_hexdigit()));
    }

    #[test]
    fn models_come_from_the_model_select_of_the_session() {
        let answer = json!({"sessionId": "s", "configOptions": [
            {"id": "mode", "category": "mode", "type": "select",
             "options": [{"value": "ask", "name": "Ask"}]},
            {"id": "model", "category": "model", "type": "select", "options": [
                {"value": "mistral-5-0-flash", "name": "Flash"},
                {"value": "zai-glm-5-3", "name": "GLM"}
            ]},
            {"id": "thinking", "type": "select", "options": [{"value": "high", "name": "High"}]}
        ]});
        assert_eq!(models_of(&answer), ["mistral-5-0-flash", "zai-glm-5-3"]);
        // Choices grouped under a header.
        let grouped = json!({"configOptions": [{"category": "model", "options": [
            {"group": "other", "name": "Other", "options": [{"value": "m", "name": "M"}]}
        ]}]});
        assert_eq!(models_of(&grouped), ["m"]);
        assert!(models_of(&json!({"configOptions": []})).is_empty());
        assert!(models_of(&json!({})).is_empty());
    }

    #[test]
    fn reasoning_levels_map_to_the_three_of_vibe() {
        use Effort::*;
        assert_eq!(thinking_of(None), "low");
        assert_eq!(thinking_of(Some(Off)), "low");
        assert_eq!(thinking_of(Some(Low)), "low");
        assert_eq!(thinking_of(Some(Medium)), "high");
        assert_eq!(thinking_of(Some(High)), "high");
        assert_eq!(thinking_of(Some(Max)), "max");
    }

    #[test]
    fn errors_are_told_apart() {
        let error = |code: i64, message: &str| json!({"code": code, "message": message});
        assert!(matches!(
            classify(&error(-32000, "HTTP 401 Unauthorized")),
            VibeError::NotSignedIn(_)
        ));
        assert!(matches!(
            classify(&error(-32000, "Authentication required")),
            VibeError::NotSignedIn(_)
        ));
        for message in [
            "402 payment required",
            "429 too many requests",
            "usage limit reached",
            "Quota exceeded",
            "Vibe pauses at 100%",
        ] {
            assert!(
                matches!(classify(&error(-32000, message)), VibeError::Limit(_)),
                "{message}"
            );
        }
        assert!(matches!(
            classify(&json!({"code": 402, "message": "x"})),
            VibeError::Limit(_)
        ));
        // A code is a number of its own, not digits of another one.
        for message in [
            "boom",
            "prompt too long: 140200 tokens",
            "request 84291 failed",
            "line 14013",
        ] {
            assert!(
                matches!(classify(&error(-32603, message)), VibeError::Failed(_)),
                "{message}"
            );
        }
    }
}
