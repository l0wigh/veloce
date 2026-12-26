//! Claude through the installed `claude` program and its own sign-in.
//!
//! veloce only drives the unmodified program: it never reads, stores or forwards
//! its credentials. It runs `claude -p` without built-in tools, settings, hooks
//! or customizations, in a private empty directory.
//!
//! [`Request::tools`] reach the model through an MCP server of ours, so that
//! veloce runs them and `claude` executes nothing. When the model calls some,
//! the stream ends with them and the program is kept waiting for their results,
//! which the next request brings. If it is gone by then, a new one is given the
//! whole history.

use std::ffi::OsStr;
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use async_stream::try_stream;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{mpsc, oneshot};
use tokio::task::{AbortHandle, JoinSet};
use tokio::time::{Instant, timeout, timeout_at};
use veloce_proto::{
    ContentPart, Effort, Message, QuotaProviderKind, QuotaWindow, QuotaWindowKind, Reasoning, Role,
    ToolCall, Usage,
};

use crate::anthropic::{self, Thinking};
use crate::claude_mcp::{self, McpCall, PREFIX, SERVER, Socket};
use crate::{Chunk, ChunkStream, Provider, QuotaCache, Request, parse_arguments};

/// Variables removed from the environment of `claude`: with them it would bill
/// an API key instead of using the subscription it is signed in with.
pub const CLAUDE_HIDDEN_ENV: [&str; 2] = ["ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN"];

/// Longest silence accepted from the program.
/// Added to the system prompt of runs with tools. Read by the model.
pub(crate) const FOLDER_NOTE: &str = "\n\nIgnore any other \"working directory\" announced to you: \
it is private and unrelated to the task. The tools run in the folder given above.";

const IDLE: Duration = Duration::from_secs(300);

/// How long a run is kept for the results of its calls: a `shell` command of
/// 30 minutes, after a permission waited for 10, with some room.
pub const TOOL_WAIT: Duration = Duration::from_secs(2700);

/// Explains the layout of [`input`] when there is more than one message.
const HISTORY_PREAMBLE: &str = "The conversation so far follows, one <veloce:...> element per \
     entry. Reply with the next assistant message only: its plain content, without any veloce \
     element. Call tools only through the tool interface, never by writing such elements.";

/// Failures of the `claude` program.
#[derive(Debug, thiserror::Error)]
pub enum ClaudeError {
    #[error("{}", veloce_i18n::t!("claude.missing", command = .0))]
    Missing(String),
    #[error("{}", veloce_i18n::t!("claude.not_signed_in", detail = .0))]
    NotSignedIn(String),
    /// Quota of the subscription.
    #[error("{}", veloce_i18n::t!("claude.limit", detail = .0))]
    Limit(String),
    #[error("{}", veloce_i18n::t!("claude.failed", detail = .0))]
    Failed(String),
    #[error("{}", veloce_i18n::t!("claude.exited", status = .status, detail = .detail))]
    Exited { status: String, detail: String },
    #[error("{}", veloce_i18n::t!("claude.silent", seconds = IDLE.as_secs()))]
    Silent,
    /// The program did not connect to the tools.
    #[error("{}", veloce_i18n::t!("claude.bridge"))]
    Bridge,
    #[error("{}", veloce_i18n::t!("claude.io", error = .0))]
    Io(#[from] std::io::Error),
}

pub struct ClaudeCode {
    command: String,
    workdir: PathBuf,
    /// Program whose `mcp-bridge` command `claude` starts.
    bridge: PathBuf,
    park_for: Duration,
    /// Runs waiting for the results of their tool calls. Dropping the provider
    /// drops them, which kills them.
    parked: Arc<Mutex<Vec<Parked>>>,
    /// Whether a reasoning level that could not be applied was already told.
    warned: Arc<AtomicBool>,
    /// The program refused the reasoning options: too old to have them.
    no_reasoning: Arc<AtomicBool>,
    /// Where the last subscription windows are published, and under which name.
    quotas: Option<(QuotaCache, String)>,
}

impl ClaudeCode {
    /// `workdir` is a private empty directory, created on use.
    pub fn new(command: &str, workdir: PathBuf) -> Self {
        Self {
            command: command.to_owned(),
            workdir,
            bridge: this_program().unwrap_or_else(|_| "veloce".into()),
            park_for: TOOL_WAIT,
            parked: Arc::default(),
            warned: Arc::default(),
            no_reasoning: Arc::default(),
            quotas: None,
        }
    }

    /// Publishes the quota windows of the real streams under `provider`.
    pub fn with_quotas(mut self, cache: QuotaCache, provider: &str) -> Self {
        self.quotas = Some((cache, provider.to_owned()));
        self
    }

    /// Another program than the current one for `mcp-bridge`.
    pub fn with_bridge(mut self, program: PathBuf) -> Self {
        self.bridge = program;
        self
    }

    /// How long a run waits for the results of its tool calls.
    pub fn with_tool_wait(mut self, wait: Duration) -> Self {
        self.park_for = wait;
        self
    }
}

/// Path of the running binary, even once an update has put another file there.
/// To be used instead of `std::env::current_exe` by a process that lasts.
pub fn this_program() -> std::io::Result<PathBuf> {
    std::env::current_exe().map(unmarked)
}

/// Linux marks the path of a replaced binary.
fn unmarked(path: PathBuf) -> PathBuf {
    let bytes = path.as_os_str().as_bytes();
    match bytes.strip_suffix(b" (deleted)") {
        Some(replaced) => OsStr::from_bytes(replaced).into(),
        None => path,
    }
}

#[cfg(test)]
mod program_tests {
    use super::*;

    #[test]
    fn the_program_waits_for_a_tool_longer_than_we_do() {
        let request = Request {
            model: "m".into(),
            system: String::new(),
            messages: Vec::new(),
            max_tokens: None,
            reasoning: None,
            tools: Vec::new(),
            session: None,
        };
        let (path, bridge) = (
            Path::new("/nowhere"),
            Some((Path::new("v"), Path::new("s"))),
        );
        let built = command("claude", path, path, &request, bridge, TOOL_WAIT, None);
        let envs: Vec<_> = built.as_std().get_envs().collect();
        let wait = (TOOL_WAIT + Duration::from_secs(60))
            .as_millis()
            .to_string();
        assert!(envs.contains(&(OsStr::new("MCP_TOOL_TIMEOUT"), Some(OsStr::new(&wait)))));
        let config = built.as_std().get_args().find_map(|a| {
            a.to_str()?
                .contains("mcpServers")
                .then(|| a.to_str().unwrap().to_owned())
        });
        assert!(config.unwrap().contains(&format!("\"timeout\":{wait}")));
    }

    #[test]
    fn the_built_in_question_tool_of_claude_code_is_off() {
        let request = Request {
            model: "m".into(),
            system: String::new(),
            messages: Vec::new(),
            max_tokens: None,
            reasoning: None,
            tools: Vec::new(),
            session: None,
        };
        let path = Path::new("/nowhere");
        for bridge in [None, Some((Path::new("v"), Path::new("s")))] {
            let built = command("claude", path, path, &request, bridge, TOOL_WAIT, None);
            let args: Vec<_> = built.as_std().get_args().collect();
            let at = |flag: &str| args.iter().position(|a| *a == OsStr::new(flag));
            // No built-in tool at all, and this one named as refused.
            assert_eq!(args[at("--tools").unwrap() + 1], OsStr::new(""));
            let refused = at("--disallowedTools").expect("AskUserQuestion is not refused");
            assert_eq!(args[refused + 1], OsStr::new("AskUserQuestion"));
        }
    }

    #[test]
    fn the_mark_of_a_replaced_binary_is_not_part_of_its_path() {
        let path = Path::new("/home/x/.local/bin/veloce");
        assert_eq!(unmarked("/home/x/.local/bin/veloce (deleted)".into()), path);
        assert_eq!(unmarked(path.into()), path);
    }
}

/// The system prompt on disk, so that its length is not bound by the argument
/// size limit. Removed on drop.
struct PromptFile(PathBuf);

impl PromptFile {
    fn create(workdir: &Path, system: &str) -> std::io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(workdir)?;
        std::fs::set_permissions(workdir, std::fs::Permissions::from_mode(0o700))?;
        let file = Self(workdir.join(format!(
            "system-{}-{}.txt",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        )));
        // An empty prompt would bring back the one of Claude Code.
        let system = if system.is_empty() {
            "You are a helpful assistant."
        } else {
            system
        };
        std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&file.0)?
            .write_all(system.as_bytes())?;
        Ok(file)
    }
}

impl Drop for PromptFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Keeps a content from closing its element or opening another one.
pub(crate) fn escape(text: &str) -> String {
    text.replace("<veloce:", "<veloce_:")
        .replace("</veloce:", "</veloce_:")
}

pub(crate) fn element(tag: &str, attributes: &str, content: &str) -> String {
    format!("<veloce:{tag}{attributes}>\n{content}\n</veloce:{tag}>")
}

/// The whole history as one user message.
///
/// `--input-format stream-json` answers every user message it reads, and replayed
/// assistant turns and tool results do not survive reliably, so a history is
/// written out as text, one content block per entry: a longer history then keeps
/// the same prefix, which the prompt cache can reuse.
fn input(messages: &[Message]) -> Value {
    json!({"type": "user", "message": {"role": "user", "content": content(messages)}})
}

/// The content blocks of [`input`], in the form of the Anthropic API.
pub(crate) fn content(messages: &[Message]) -> Vec<Value> {
    let block = |text: String| json!({"type": "text", "text": text});
    match messages {
        [only] if only.role == Role::User => only
            .content
            .iter()
            .filter_map(|part| match part {
                ContentPart::Text { text } => Some(block(text.clone())),
                ContentPart::Image {
                    media_type,
                    data: Some(data),
                    ..
                } => Some(image(media_type, data)),
                ContentPart::Image { name, .. } => Some(block(format!("[image: {name}]"))),
                part => crate::answer_of(part).map(block),
            })
            .collect(),
        _ => std::iter::once(block(HISTORY_PREAMBLE.to_owned()))
            .chain(messages.iter().flat_map(entries))
            .collect(),
    }
}

fn image(media_type: &str, data: &str) -> Value {
    json!({"type": "image", "source": {"type": "base64", "media_type": media_type, "data": data}})
}

fn entries(message: &Message) -> Vec<Value> {
    let block = |text: String| json!({"type": "text", "text": text});
    let mut out = Vec::new();
    let mut assistant = Vec::new();
    for part in &message.content {
        match part {
            ContentPart::Text { text } if text.is_empty() => {}
            ContentPart::Text { text } if message.role == Role::Assistant => {
                // Kept before they were left out, it would encourage others.
                let text = crate::imitation::clean(text);
                if !text.trim().is_empty() {
                    assistant.push(escape(&text));
                }
            }
            ContentPart::Text { text } => out.push(block(element("user", "", &escape(text)))),
            // Its name in the text, then the image itself.
            ContentPart::Image {
                media_type,
                name,
                data,
                ..
            } => {
                let label = format!("[image: {name}]");
                out.push(block(element("user", "", &escape(&label))));
                out.extend(data.as_ref().map(|data| image(media_type, data)));
            }
            ContentPart::ToolCall(call) => assistant.push(element(
                "tool_call",
                &format!(" id=\"{}\" name=\"{}\"", call.id, call.name),
                &escape(&call.arguments.to_string()),
            )),
            ContentPart::ToolResult {
                call_id,
                content,
                is_error,
            } => out.push(block(element(
                "tool_result",
                &format!(" call_id=\"{call_id}\" is_error=\"{is_error}\""),
                &escape(content),
            ))),
            ContentPart::Answer { .. }
            | ContentPart::Replies { .. }
            | ContentPart::GoalNudge(_)
            | ContentPart::Spoken => {
                out.extend(crate::answer_of(part).map(block));
            }
            // Signed for the API call that produced it: it cannot be replayed.
            ContentPart::Reasoning(_) | ContentPart::File(_) => {}
        }
    }
    if !assistant.is_empty() {
        out.push(block(element("assistant", "", &assistant.join("\n"))));
    }
    out
}

/// `kill_on_drop` does nothing if veloce is killed or aborts. A program waiting
/// for a tool would then see it fail and ask the model once more.
#[cfg(target_os = "linux")]
pub(crate) fn die_with_us(command: &mut Command) {
    // SAFETY: `prctl` is async-signal-safe and touches nothing of ours. The
    // signal follows the spawning thread, a runtime thread that lives as long
    // as the runtime.
    unsafe {
        command.pre_exec(|| {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
            Ok(())
        });
    }
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn die_with_us(_: &mut Command) {}

/// How a reasoning level is given to the program.
#[derive(Debug, Default, Clone)]
struct Plan {
    args: Vec<&'static str>,
    /// Thinking budget, for the models without effort.
    budget: Option<u32>,
    warning: Option<String>,
}

impl Plan {
    fn new(model: &str, level: Effort, max_tokens: Option<u32>) -> Self {
        // What the aliases of the program stand for today.
        let id = match model.split('[').next().unwrap_or(model) {
            "opus" | "opusplan" | "best" | "default" => "claude-opus-5-5",
            "sonnet" => "claude-sonnet-5-5",
            "haiku" => "claude-haiku-5-5",
            "fable" => "claude-fable-5-2",
            _ => model,
        };
        let mut plan = Self::default();
        let Some(thinking) = anthropic::thinking_of(id) else {
            plan.warning = Some(anthropic::unsupported(model, level));
            return plan;
        };
        if level == Effort::Off {
            if matches!(
                thinking,
                Thinking::Always | Thinking::AdaptiveApiOff | Thinking::BetweenTools
            ) {
                plan.args = vec!["--effort", "low"];
                plan.warning = Some(anthropic::lowest(model));
            } else {
                plan.args = vec!["--thinking", "disabled"];
            }
            return plan;
        }
        if thinking == Thinking::Budget {
            // The program's own limit is 32 000 for these models; some of it
            // is left to the answer.
            let limit = max_tokens.map_or(23_808, |max| max / 2);
            plan.budget = anthropic::budget(level, limit);
            if plan.budget.is_none() {
                plan.warning = Some(anthropic::unsupported(model, level));
                return plan;
            }
        } else {
            let effort = if thinking == Thinking::BudgetAndEffort {
                level.min(Effort::High)
            } else {
                level
            };
            if effort != level {
                plan.warning = Some(anthropic::capped(model, level, effort.as_str()));
            }
            plan.args = vec!["--effort", effort.as_str()];
        }
        // Without it the program asks for no reasoning text.
        plan.args.extend(["--thinking-display", "summarized"]);
        plan
    }

    fn apply(&self, command: &mut Command) {
        // Both would override what is asked here.
        command
            .env_remove("CLAUDE_CODE_EFFORT_LEVEL")
            .env_remove("MAX_THINKING_TOKENS")
            .args(&self.args);
        if let Some(budget) = self.budget {
            command.env("MAX_THINKING_TOKENS", budget.to_string());
        }
    }
}

/// Longest wait for the list of models: the program answers in a few seconds.
const LIST_WAIT: Duration = Duration::from_secs(20);

/// Models the installed program offers, the recommended one first. It has no
/// listing command, but announces them in its answer to the `initialize`
/// control request (2.1.357, 23/12/2026). No message is sent: no model is
/// called. The program is killed as soon as it has answered.
pub async fn list_models(program: &str, workdir: &Path) -> Result<Vec<String>, ClaudeError> {
    let dir = crate::vibe::WorkDir::create(&workdir.join("models"))?;
    let mut command = Command::new(program);
    command
        .args(["-p", "--verbose"])
        .args(["--input-format", "stream-json"])
        .args(["--output-format", "stream-json"])
        .args(["--tools", "", "--strict-mcp-config"])
        .args(["--setting-sources", "", "--disable-slash-commands"])
        .args(["--no-session-persistence", "--safe-mode"])
        .current_dir(&dir.0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    die_with_us(&mut command);
    for name in CLAUDE_HIDDEN_ENV {
        command.env_remove(name);
    }
    let mut child = command.spawn().map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => ClaudeError::Missing(program.to_owned()),
        _ => ClaudeError::Io(e),
    })?;
    let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        return Err(ClaudeError::Io(std::io::ErrorKind::BrokenPipe.into()));
    };
    let ask = json!({"type": "control_request", "request_id": "models",
                     "request": {"subtype": "initialize"}});
    let answer = async {
        stdin.write_all(format!("{ask}\n").as_bytes()).await?;
        stdin.flush().await?;
        let mut lines = BufReader::new(stdout).lines();
        while let Some(line) = lines.next_line().await? {
            if let Ok(event) = serde_json::from_str::<Value>(&line)
                && event["type"] == "control_response"
            {
                return Ok(models_of(&event["response"]["response"]));
            }
        }
        Err(ClaudeError::Failed("no list of models".into()))
    };
    timeout(LIST_WAIT, answer)
        .await
        .unwrap_or_else(|_| Err(ClaudeError::Failed("no list of models in time".into())))
}

/// Full names of the models of an `initialize` answer, each once: an alias
/// (`opus`) stands for the model it resolves to.
fn models_of(answer: &Value) -> Vec<String> {
    let mut models: Vec<String> = Vec::new();
    for model in answer["models"].as_array().into_iter().flatten() {
        let name = model["resolvedModel"]
            .as_str()
            .or_else(|| model["value"].as_str().filter(|value| *value != "default"));
        if let Some(name) = name
            && !models.iter().any(|known| known == name)
        {
            models.push(name.to_owned());
        }
    }
    models
}

/// `bridge` is the program and socket of the MCP server, if there are tools.
fn command(
    program: &str,
    workdir: &Path,
    system: &Path,
    request: &Request,
    bridge: Option<(&Path, &Path)>,
    park_for: Duration,
    plan: Option<&Plan>,
) -> Command {
    let mut command = Command::new(program);
    command
        .args(["-p", "--verbose", "--include-partial-messages"])
        .args(["--input-format", "stream-json"])
        .args(["--output-format", "stream-json"])
        .args(["--model", &request.model])
        .arg("--system-prompt-file")
        .arg(system)
        // No built-in tools, other MCP servers, hooks, skills or settings. Not
        // `--bare`, which ignores the subscription.
        .args(["--tools", "", "--strict-mcp-config"])
        // `--tools ""` already leaves none; the built-in question tool must not
        // short-circuit `ask_user` whatever the program does with that option.
        .args(["--disallowedTools", "AskUserQuestion"])
        .args(["--setting-sources", "", "--disable-slash-commands"])
        .arg("--no-session-persistence")
        .current_dir(workdir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    die_with_us(&mut command);
    // After a failed stream, the program would retry without streaming: its
    // answer and tool calls would never reach veloce.
    command.env("CLAUDE_CODE_DISABLE_NONSTREAMING_FALLBACK", "1");
    for name in CLAUDE_HIDDEN_ENV {
        command.env_remove(name);
    }
    if let Some(max) = request.max_tokens {
        command.env("CLAUDE_CODE_MAX_OUTPUT_TOKENS", max.to_string());
    }
    // Absent a level, the program is left exactly as it is.
    if let Some(plan) = plan {
        plan.apply(&mut command);
    }
    let Some((bridge, socket)) = bridge else {
        // Also turns off CLAUDE.md, memory and plugins, but MCP servers too.
        command.arg("--safe-mode");
        return command;
    };
    // Longer than we wait, so that only veloce gives up on a call.
    let wait = (park_for + Duration::from_secs(60)).as_millis() as u64;
    let config = json!({"mcpServers": {SERVER: {
        "type": "stdio",
        "command": bridge,
        "args": ["mcp-bridge", "--socket", socket],
        "timeout": wait,
        "alwaysLoad": true,
    }}});
    command
        .args(["--mcp-config", &config.to_string()])
        .args(["--allowedTools", &format!("{PREFIX}*")])
        // Whatever is not allowed is refused without asking anyone.
        .args([
            "--permission-mode",
            "dontAsk",
            "--permission-prompts",
            "none",
        ])
        .args(["--settings", r#"{"disableAllHooks":true}"#])
        // What `--safe-mode` would have turned off.
        .env("CLAUDE_CODE_DISABLE_CLAUDE_MDS", "1")
        .env("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1")
        .env("MCP_TOOL_TIMEOUT", wait.to_string())
        .env("CLAUDE_CODE_MCP_TOOL_IDLE_TIMEOUT", "0")
        .env("CLAUDE_CODE_MCP_AUTO_BACKGROUND_MS", "0")
        .env("CLAUDE_CODE_DISABLE_BACKGROUND_TASKS", "1")
        .env("ENABLE_TOOL_SEARCH", "false");
    command
}

/// Error of a `result` event. `kind` is the `error` of the last assistant event.
fn failure(result: &Value, kind: &str, rejected: bool) -> ClaudeError {
    let detail = result["result"]
        .as_str()
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
        .or_else(|| result["errors"].as_array().map(|e| json!(e).to_string()))
        .unwrap_or_else(|| result["subtype"].as_str().unwrap_or_default().to_owned());
    let detail: String = detail.chars().take(500).collect();
    let status = result["api_error_status"].as_u64();
    if kind == "authentication_failed" || status == Some(401) {
        ClaudeError::NotSignedIn(detail)
    } else if kind == "rate_limit" || status == Some(429) || rejected {
        ClaudeError::Limit(detail)
    } else {
        ClaudeError::Failed(detail)
    }
}

fn usage(result: &Value) -> Usage {
    let count = |name: &str| result["usage"][name].as_u64().unwrap_or(0);
    let cache_read_tokens = count("cache_read_input_tokens");
    let cache_write_tokens = count("cache_creation_input_tokens");
    Usage {
        input_tokens: count("input_tokens") + cache_read_tokens + cache_write_tokens,
        output_tokens: count("output_tokens"),
        cache_read_tokens,
        cache_write_tokens,
    }
}

/// The subscription windows in a headless `rate_limit_event`. Claude reports
/// utilization as a fraction (0–1), unlike the statusline percentage (0–100).
/// Slightly past the limit it can exceed 1: that is a full window, capped at
/// 100 %. Missing or malformed windows are left unavailable, never invented.
fn quota_windows(data: &Value) -> Vec<QuotaWindow> {
    let unified = &data["rate_limit_info"]["unifiedWindows"];
    [
        ("five_hour", QuotaWindowKind::FiveHour),
        ("seven_day", QuotaWindowKind::Weekly),
    ]
    .into_iter()
    .filter_map(|(name, kind)| {
        let window = &unified[name];
        let used = window["utilization"].as_f64()?;
        if !used.is_finite() || !(0.0..=2.0).contains(&used) {
            return None;
        }
        let reset = &window["resetsAt"];
        let resets_at = reset.as_i64();
        if !reset.is_null() && resets_at.is_none() {
            return None;
        }
        Some(QuotaWindow {
            kind,
            used_percent: (used * 100.0).min(100.0),
            resets_at,
        })
    })
    .collect()
}

#[cfg(test)]
mod quota_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn unified_windows_are_percentages_and_bad_values_stay_unavailable() {
        let event = json!({"rate_limit_info": {"unifiedWindows": {
            "five_hour": {"utilization": 0.0, "resetsAt": 100},
            "seven_day": {"utilization": 0.425, "resetsAt": 200}
        }}});
        let windows = quota_windows(&event);
        assert_eq!(windows.len(), 2);
        assert_eq!(windows[0].kind, QuotaWindowKind::FiveHour);
        assert_eq!(windows[0].used_percent, 0.0);
        assert_eq!(windows[0].resets_at, Some(100));
        assert_eq!(windows[1].kind, QuotaWindowKind::Weekly);
        assert_eq!(windows[1].used_percent, 42.5);
        assert_eq!(windows[1].resets_at, Some(200));

        let over = json!({"rate_limit_info": {"unifiedWindows": {
            "five_hour": {"utilization": 1.04, "resetsAt": 100}
        }}});
        assert_eq!(quota_windows(&over)[0].used_percent, 100.0);

        for bad in [-0.1, 2.1, 42.0] {
            let event = json!({"rate_limit_info": {"unifiedWindows": {
                "five_hour": {"utilization": bad, "resetsAt": 100}
            }}});
            assert!(quota_windows(&event).is_empty(), "{bad}");
        }
        assert!(quota_windows(&json!({"rate_limit_info": {"status": "allowed"}})).is_empty());
        for bad in [json!(1.5), json!("200"), json!(true)] {
            assert!(
                quota_windows(&json!({"rate_limit_info": {"unifiedWindows": {
                    "five_hour": {"utilization": 0.2, "resetsAt": bad}
                }}}))
                .is_empty(),
                "{bad}"
            );
        }
        assert!(
            quota_windows(&json!({"rate_limit_info": {"unifiedWindows": {
                "five_hour": {"utilization": 0.2}
            }}}))[0]
                .resets_at
                .is_none()
        );
    }
}

/// Aborts a task when dropped.
pub(crate) struct Abort(pub(crate) AbortHandle);

impl Drop for Abort {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// A running `claude`. Dropping it kills the program and stops its tasks.
struct Run {
    child: Child,
    /// Lines of its output, read on a task so that it never blocks on us.
    lines: mpsc::UnboundedReceiver<String>,
    errors: oneshot::Receiver<String>,
    /// Calls received by the MCP server; closed without tools.
    calls: mpsc::UnboundedReceiver<McpCall>,
    /// Calls whose result has not come yet.
    waiting: Vec<McpCall>,
    /// Results that the program has not asked for yet.
    results: Vec<(ToolCall, String, bool)>,
    /// Usage already given in the `Done` of earlier requests.
    reported: Usage,
    _tasks: JoinSet<()>,
    _system: PromptFile,
}

impl Run {
    fn start(
        program: &str,
        workdir: &Path,
        bridge: &Path,
        park_for: Duration,
        request: &Request,
        plan: Option<&Plan>,
    ) -> Result<Self, ClaudeError> {
        let mut prompt = request.system.clone();
        if !request.tools.is_empty() {
            prompt.push_str(FOLDER_NOTE);
        }
        let system = PromptFile::create(workdir, &prompt)?;
        let mut tasks = JoinSet::new();
        let (sender, calls) = mpsc::unbounded_channel();
        let mut socket = None;
        if !request.tools.is_empty() {
            let (dir, listener) = Socket::bind()?;
            socket = Some(dir.path());
            tasks.spawn(claude_mcp::serve(
                dir,
                listener,
                request.tools.clone(),
                sender,
            ));
        }
        let bridge = socket.as_deref().map(|socket| (bridge, socket));
        let mut child = command(program, workdir, &system.0, request, bridge, park_for, plan)
            .spawn()
            .map_err(|e| match e.kind() {
                std::io::ErrorKind::NotFound => ClaudeError::Missing(program.to_owned()),
                _ => ClaudeError::Io(e),
            })?;
        let (Some(mut stdin), Some(stdout), Some(mut stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            return Err(ClaudeError::Io(std::io::ErrorKind::BrokenPipe.into()));
        };
        // All on their own task, so that no full pipe blocks the program.
        // A failed write shows up as the exit of the program.
        let line = format!("{}\n", input(&request.messages));
        tasks.spawn(async move {
            let _ = stdin.write_all(line.as_bytes()).await;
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
            lines,
            errors,
            calls,
            waiting: Vec::new(),
            results: Vec::new(),
            reported: Usage::default(),
            _tasks: tasks,
            _system: system,
        })
    }

    /// Gives each waiting call its result, if it has come.
    fn answer(&mut self) {
        let mut i = 0;
        while i < self.waiting.len() {
            let call = &self.waiting[i];
            let found = self
                .results
                .iter()
                .position(|(asked, ..)| match &call.tool_use_id {
                    Some(id) => *id == asked.id,
                    None => call.name == asked.name && call.arguments == asked.arguments,
                });
            match found {
                Some(found) => {
                    let (_, content, is_error) = self.results.remove(found);
                    self.waiting.remove(i).answer(&content, is_error);
                }
                None => i += 1,
            }
        }
    }

    /// Why the program ended without a result.
    async fn exited(mut self) -> ClaudeError {
        let status = match self.child.wait().await {
            Ok(status) => status,
            Err(e) => return ClaudeError::Io(e),
        };
        // A process left behind by the program could keep the pipe open.
        let detail = match timeout(Duration::from_secs(2), self.errors).await {
            Ok(Ok(text)) => tail(&text, 500),
            _ => String::new(),
        };
        ClaudeError::Exited {
            status: status.to_string(),
            detail,
        }
    }
}

/// A run suspended on tool calls, with what was asked of it.
struct Parked {
    id: u64,
    /// The request it answers.
    request: Request,
    calls: Vec<ToolCall>,
    run: Run,
    _expiry: Abort,
}

fn lock(parked: &Mutex<Vec<Parked>>) -> MutexGuard<'_, Vec<Parked>> {
    parked.lock().unwrap_or_else(PoisonError::into_inner)
}

fn park(
    parked: &Arc<Mutex<Vec<Parked>>>,
    wait: Duration,
    request: Request,
    calls: Vec<ToolCall>,
    run: Run,
) {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let map: Weak<_> = Arc::downgrade(parked);
    let mut list = lock(parked);
    let expiry = tokio::spawn(async move {
        tokio::time::sleep(wait).await;
        if let Some(map) = map.upgrade() {
            lock(&map).retain(|p| p.id != id);
        }
    });
    list.push(Parked {
        id,
        request,
        calls,
        run,
        _expiry: Abort(expiry.abort_handle()),
    });
}

/// The results `request` brings for the calls of `parked`, if it continues it:
/// same setup and history, followed by those calls and their results.
fn results(parked: &Parked, request: &Request) -> Option<Vec<(ToolCall, String, bool)>> {
    results_of(&parked.request, &parked.calls, request)
}

/// Whether `new` is the history `old` was sent with. The notes of a turn (plan,
/// goal, processes) are added to the last user message of what is sent and not
/// kept: that message may come back without them, as trailing text parts.
pub(crate) fn same_history(old: &[Message], new: &[Message]) -> bool {
    let (Some((old_last, old_head)), Some((new_last, new_head))) =
        (old.split_last(), new.split_last())
    else {
        return old.is_empty() && new.is_empty();
    };
    old_head == new_head
        && (old_last == new_last
            || old_last.role == Role::User
                && new_last.role == Role::User
                && old_last.content.len() > new_last.content.len()
                && old_last.content.starts_with(&new_last.content)
                && old_last.content[new_last.content.len()..]
                    .iter()
                    .all(|p| matches!(p, ContentPart::Text { .. })))
}

/// The same for the run that answered `old` with `calls`.
pub(crate) fn results_of(
    old: &Request,
    calls: &[ToolCall],
    request: &Request,
) -> Option<Vec<(ToolCall, String, bool)>> {
    let [head @ .., assistant, tool] = request.messages.as_slice() else {
        return None;
    };
    if old.model != request.model
        || old.system != request.system
        || old.max_tokens != request.max_tokens
        || old.reasoning != request.reasoning
        || old.tools != request.tools
        || !same_history(&old.messages, head)
        || assistant.role != Role::Assistant
        || tool.role != Role::Tool
        || tool.content.len() < calls.len()
    {
        return None;
    }
    let made = assistant.content.iter().filter_map(|p| match p {
        ContentPart::ToolCall(call) => Some(call),
        _ => None,
    });
    if !made.eq(calls) {
        return None;
    }
    let (given, beside) = tool.content.split_at(calls.len());
    // The program only takes results: the answers of bots that came meanwhile go
    // with the last one. Anything else needs a new run.
    let answers: Option<Vec<String>> = beside.iter().map(crate::answer_of).collect();
    let answers = answers?;
    let mut results: Vec<(ToolCall, String, bool)> = calls
        .iter()
        .zip(given)
        .map(|(call, part)| match part {
            ContentPart::ToolResult {
                call_id,
                content,
                is_error,
            } if *call_id == call.id => Some((call.clone(), content.clone(), *is_error)),
            _ => None,
        })
        .collect::<Option<_>>()?;
    let last = results.last_mut()?;
    for answer in answers {
        last.1.push_str("\n\n");
        last.1.push_str(&answer);
    }
    Some(results)
}

/// Takes the run that `request` continues. A run whose calls get their results
/// in another context is of no use any more: it is killed.
fn resume(parked: &Mutex<Vec<Parked>>, request: &Request) -> Option<Run> {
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
    let mut list = lock(parked);
    let mine = |p: &Parked| p.calls.iter().any(|c| answered.contains(&c.id.as_str()));
    while let Some(i) = list.iter().position(mine) {
        let mut found = list.swap_remove(i);
        let Some(results) = results(&found, request) else {
            continue;
        };
        // Dead, or its bridge is.
        if !matches!(found.run.child.try_wait(), Ok(None)) || found.run.calls.is_closed() {
            continue;
        }
        found.run.results = results;
        return Some(found.run);
    }
    None
}

/// Usage of one message of the model, from its `message_start` event.
fn started(usage: &Value) -> Usage {
    let count = |name: &str| usage[name].as_u64().unwrap_or(0);
    let cache_read_tokens = count("cache_read_input_tokens");
    let cache_write_tokens = count("cache_creation_input_tokens");
    Usage {
        input_tokens: count("input_tokens") + cache_read_tokens + cache_write_tokens,
        output_tokens: count("output_tokens"),
        cache_read_tokens,
        cache_write_tokens,
    }
}

fn add(total: &mut Usage, part: Usage) {
    total.input_tokens += part.input_tokens;
    total.output_tokens += part.output_tokens;
    total.cache_read_tokens += part.cache_read_tokens;
    total.cache_write_tokens += part.cache_write_tokens;
}

/// `total` minus `part`, field by field.
fn without(total: Usage, part: Usage) -> Usage {
    Usage {
        input_tokens: total.input_tokens.saturating_sub(part.input_tokens),
        output_tokens: total.output_tokens.saturating_sub(part.output_tokens),
        cache_read_tokens: total
            .cache_read_tokens
            .saturating_sub(part.cache_read_tokens),
        cache_write_tokens: total
            .cache_write_tokens
            .saturating_sub(part.cache_write_tokens),
    }
}

/// A `tool_use` block being received.
struct Block {
    id: String,
    name: String,
    input: Value,
    partial: String,
}

enum Next {
    Line(Option<String>),
    Call(McpCall),
}

impl Provider for ClaudeCode {
    fn stream(&self, request: Request) -> ChunkStream {
        let (program, workdir) = (self.command.clone(), self.workdir.clone());
        let (bridge, park_for) = (self.bridge.clone(), self.park_for);
        let parked = self.parked.clone();
        let quotas = self.quotas.clone();
        let (no_reasoning, warned) = (self.no_reasoning.clone(), self.warned.clone());
        let mut plan = request
            .reasoning
            .map(|level| Plan::new(&request.model, level, request.max_tokens));
        let mut warning = plan.as_ref().and_then(|p| p.warning.clone());
        if plan.is_some() && no_reasoning.load(Ordering::Relaxed) {
            plan = None;
            warning = Some(veloce_i18n::t!("providers.reasoning_old_claude"));
        }
        let warning = warning.filter(|_| !warned.swap(true, Ordering::Relaxed));
        crate::imitation::guard(Box::pin(try_stream! {
            if let Some(warning) = warning {
                yield Chunk::Warning(warning);
            }
            let start = |plan: Option<&Plan>| {
                Run::start(&program, &workdir, &bridge, park_for, &request, plan)
            };
            // Dropping the stream drops the run, which kills the program.
            let (mut run, mut resumed) = match resume(&parked, &request) {
                Some(run) => (run, true),
                None => (start(plan.as_ref())?, false),
            };
            let mut thinking = String::new();
            let mut kind = String::new();
            let mut rejected = false;
            let mut block: Option<Block> = None;
            let mut calls: Vec<ToolCall> = Vec::new();
            let mut message = Usage::default();

            let mut deadline = Instant::now() + IDLE;

            let (usage, stop_reason) = loop {
                run.answer();
                let next = timeout_at(deadline, async {
                    tokio::select! {
                        biased;
                        Some(call) = run.calls.recv() => Next::Call(call),
                        line = run.lines.recv() => Next::Line(line),
                    }
                });
                let line = match next.await.map_err(|_| ClaudeError::Silent)? {
                    Next::Call(call) => {
                        run.waiting.push(call);
                        continue;
                    }
                    Next::Line(Some(line)) => line,
                    // Lost while it was waiting: the history replaces it.
                    Next::Line(None) if resumed => {
                        run = start(plan.as_ref())?;
                        resumed = false;
                        continue;
                    }
                    Next::Line(None) => {
                        let error = run.exited().await;
                        if plan.is_none() || !refused_option(&error) {
                            Err(error)?;
                            return;
                        }
                        // Better an answer at the default level than none.
                        plan = None;
                        no_reasoning.store(true, Ordering::Relaxed);
                        if !warned.swap(true, Ordering::Relaxed) {
                            yield Chunk::Warning(veloce_i18n::t!("providers.reasoning_old_claude"));
                        }
                        run = start(None)?;
                        continue;
                    }
                };
                let Ok(data) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                // A heartbeat of a waiting tool is not a sign of life.
                if data["type"] != "tool_progress" {
                    deadline = Instant::now() + IDLE;
                }
                match data["type"].as_str().unwrap_or_default() {
                    "system" => {
                        let failed = |servers: &Vec<Value>| {
                            servers.iter().any(|s| s["name"] == SERVER && s["status"] == "failed")
                        };
                        if data["mcp_servers"].as_array().is_some_and(failed) {
                            Err(ClaudeError::Bridge)?;
                        }
                    }
                    "stream_event" => {
                        // It went past the point where it was waiting.
                        resumed = false;
                        let event = &data["event"];
                        let delta = &event["delta"];
                        if let Some(text) = delta["text"].as_str() {
                            yield Chunk::Text(text.to_owned());
                        }
                        if let Some(text) = delta["thinking"].as_str().filter(|t| !t.is_empty()) {
                            thinking.push_str(text);
                            yield Chunk::ReasoningDelta(text.to_owned());
                        }
                        match event["type"].as_str().unwrap_or_default() {
                            "message_start" => {
                                message = started(&event["message"]["usage"]);
                                calls.clear();
                            }
                            "content_block_start" => {
                                let content = &event["content_block"];
                                let name = content["name"]
                                    .as_str()
                                    .and_then(|n| n.strip_prefix(PREFIX))
                                    .filter(|n| request.tools.iter().any(|t| t.name == *n));
                                // Claude answers itself for a tool it does not have.
                                block = name
                                    .filter(|_| content["type"] == "tool_use")
                                    .map(|name| Block {
                                        id: content["id"].as_str().unwrap_or_default().to_owned(),
                                        name: name.to_owned(),
                                        input: content["input"].clone(),
                                        partial: String::new(),
                                    });
                            }
                            "content_block_delta" => {
                                if let (Some(block), Some(part)) =
                                    (block.as_mut(), delta["partial_json"].as_str())
                                {
                                    block.partial.push_str(part);
                                }
                            }
                            "content_block_stop" => {
                                if !thinking.is_empty() {
                                    // Without signature: no other call can verify it.
                                    let text = std::mem::take(&mut thinking);
                                    yield Chunk::Reasoning(Reasoning { text, ..Reasoning::default() });
                                }
                                if let Some(block) = block.take() {
                                    let arguments = if block.partial.is_empty()
                                        && block.input.is_object()
                                    {
                                        block.input
                                    } else {
                                        parse_arguments(block.partial)
                                    };
                                    calls.push(ToolCall {
                                        id: block.id,
                                        name: block.name,
                                        arguments,
                                    });
                                }
                            }
                            "message_delta" => {
                                if let Some(output) = event["usage"]["output_tokens"].as_u64() {
                                    message.output_tokens = output;
                                }
                            }
                            "message_stop" if !calls.is_empty() => {
                                for call in &calls {
                                    yield Chunk::ToolCall(call.clone());
                                }
                                add(&mut run.reported, message);
                                // Kept before `Done`, after which nobody polls.
                                park(&parked, park_for, request.clone(), calls, run);
                                yield Chunk::Done {
                                    usage: message,
                                    stop_reason: Some("tool_use".into()),
                                };
                                return;
                            }
                            _ => {}
                        }
                    }
                    "assistant" => {
                        if let Some(error) = data["error"].as_str() {
                            kind = error.to_owned();
                        }
                    }
                    "rate_limit_event" => {
                        rejected = data["rate_limit_info"]["status"] == "rejected";
                        if let Some((cache, provider)) = &quotas {
                            cache.record(
                                provider,
                                QuotaProviderKind::ClaudeCode,
                                quota_windows(&data),
                            );
                        }
                    }
                    "result" => {
                        if data["is_error"] == true {
                            Err(failure(&data, &kind, rejected))?;
                        }
                        let stop_reason = data["stop_reason"].as_str().map(str::to_owned);
                        // The result counts the whole run.
                        break (without(usage(&data), run.reported), stop_reason);
                    }
                    _ => {}
                }
            };
            // Lets the program finish on its own before it is killed, with its
            // pipes still read. The system prompt file is removed now.
            let Run { mut child, lines, _tasks, .. } = run;
            tokio::spawn(async move {
                let _pipes = (lines, _tasks);
                let _ = timeout(Duration::from_secs(10), child.wait()).await;
            });
            yield Chunk::Done { usage, stop_reason };
        }))
    }

    fn end_turn(&self, call_ids: &[String]) {
        lock(&self.parked).retain(|p| !p.calls.iter().any(|c| call_ids.contains(&c.id)));
    }

    fn manages_context(&self) -> bool {
        true
    }
}

/// Whether the program stopped on one of the reasoning options.
fn refused_option(error: &ClaudeError) -> bool {
    matches!(error, ClaudeError::Exited { detail, .. }
        if detail.contains("unknown option '--effort")
            || detail.contains("unknown option '--thinking"))
}

/// Last `max` characters of a text.
pub(crate) fn tail(text: &str, max: usize) -> String {
    let skip = text.chars().count().saturating_sub(max);
    text.chars().skip(skip).collect()
}

#[cfg(test)]
mod image_tests {
    fn sample() -> Vec<veloce_proto::Message> {
        use veloce_proto::{ContentPart, Message, Role, ToolCall};
        let image = |data: Option<&str>| ContentPart::Image {
            media_type: "image/png".into(),
            id: "abc".into(),
            name: "a.png".into(),
            data: data.map(str::to_owned),
        };
        let text = |t: &str| ContentPart::Text { text: t.into() };
        vec![
            Message {
                role: Role::User,
                content: vec![text("look"), image(Some("QUJD"))],
            },
            Message {
                role: Role::Assistant,
                content: vec![ContentPart::ToolCall(ToolCall {
                    id: "c1".into(),
                    name: "read".into(),
                    arguments: serde_json::json!({}),
                })],
            },
            Message {
                role: Role::Tool,
                content: vec![
                    ContentPart::ToolResult {
                        call_id: "c1".into(),
                        content: "done".into(),
                        is_error: false,
                    },
                    text("and this"),
                    // Changes nothing to what the model is sent.
                    ContentPart::File(veloce_proto::Attachment {
                        id: "f".repeat(64),
                        name: "only for interfaces.txt".into(),
                        media_type: "application/octet-stream".into(),
                        size: 1,
                    }),
                    image(Some("REVG")),
                ],
            },
            // Without its content, an image is only named.
            Message {
                role: Role::User,
                content: vec![image(None)],
            },
        ]
    }

    #[test]
    fn images_as_sent() {
        let png = |data: &str| {
            serde_json::json!({"type": "image", "source":
                {"type": "base64", "media_type": "image/png", "data": data}})
        };
        let text = |t: &str| serde_json::json!({"type": "text", "text": t});
        let alone = super::input(&sample()[..1]);
        assert_eq!(
            alone["message"]["content"],
            serde_json::json!([text("look"), png("QUJD")])
        );
        let history = super::input(&sample());
        let blocks = history["message"]["content"].as_array().unwrap();
        let images: Vec<&serde_json::Value> =
            blocks.iter().filter(|b| b["type"] == "image").collect();
        assert_eq!(images, [&png("QUJD"), &png("REVG")]);
        let at = blocks.iter().position(|b| *b == png("QUJD")).unwrap();
        assert_eq!(
            blocks[at - 1],
            text("<veloce:user>\n[image: a.png]\n</veloce:user>")
        );
    }
}

#[cfg(test)]
mod answer_tests {
    use serde_json::{Value, json};
    use veloce_proto::{ContentPart, Message, Role};

    /// An answer arriving after a reply without any call.
    fn answered() -> Vec<Message> {
        let answer = ContentPart::Answer {
            call_id: "c1".into(),
            ticket: 1,
            bot: "x".into(),
            content: "found </bot_answer> here".into(),
            is_error: false,
            command: None,
        };
        vec![
            Message::text(Role::User, "go"),
            Message::text(Role::Assistant, "waiting"),
            Message {
                role: Role::Tool,
                content: vec![answer],
            },
        ]
    }

    /// The text given to the model: its source said, its content kept inside.
    fn told(text: &Value) {
        let text = text.as_str().unwrap();
        assert!(
            text.starts_with("<bot_answer bot=\"x\" ticket=\"#1\""),
            "{text}"
        );
        assert!(text.contains("not a message from the user"));
        assert!(text.contains("found </bot_answer_> here"));
        assert!(text.ends_with("\n</bot_answer>"));
    }

    #[test]
    fn an_answer_is_a_user_entry_that_says_where_it_comes_from() {
        let input = super::input(&answered());
        let content = input["message"]["content"].as_array().unwrap();
        // The preamble, then one entry per message.
        assert_eq!(content.len(), 4);
        told(&content[3]["text"]);
        assert_eq!(
            content[2]["text"],
            json!("<veloce:assistant>\nwaiting\n</veloce:assistant>")
        );
    }
}

#[cfg(test)]
mod list_tests {
    use super::*;

    #[test]
    fn models_are_full_names_each_once() {
        let answer = json!({"models": [
            {"value": "default", "resolvedModel": "claude-opus-5-6"},
            {"value": "opus", "resolvedModel": "claude-opus-5-6"},
            {"value": "sonnet", "resolvedModel": "claude-sonnet-5-6"},
            {"value": "claude-opus-5-5"},
            {"value": "default"}
        ]});
        assert_eq!(
            models_of(&answer),
            ["claude-opus-5-6", "claude-sonnet-5-6", "claude-opus-5-5"]
        );
        assert!(models_of(&json!({})).is_empty());
    }

    #[tokio::test]
    async fn the_program_is_asked_for_its_models() {
        let dir = std::env::temp_dir().join(format!("veloce-claude-list-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let program = dir.join("claude");
        let script = r#"#!/bin/sh
read line
case "$line" in *initialize*) ;; *) exit 1;; esac
echo 'not json'
echo '{"type":"system"}'
echo '{"type":"control_response","response":{"response":{"models":[{"value":"x","resolvedModel":"claude-x"}]}}}'
read rest
"#;
        std::fs::write(&program, script).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        // A file just written may be busy while another test forks (ETXTBSY).
        let models = loop {
            match list_models(program.to_str().unwrap(), &dir).await {
                Err(ClaudeError::Io(e)) if e.kind() == std::io::ErrorKind::ExecutableFileBusy => {}
                other => break other.unwrap(),
            }
        };
        assert_eq!(models, ["claude-x"]);
        let missing = list_models("/nonexistent/claude", &dir).await;
        assert!(matches!(missing, Err(ClaudeError::Missing(_))));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
