//! Claude through the installed `claude` program and its own sign-in.
//!
//! veloce only drives the unmodified program: it never reads, stores or forwards
//! its credentials. Each request is one `claude -p` run without tools, settings,
//! hooks or customizations, in a private empty directory. [`Request::tools`] is
//! ignored and the model is told nothing about them.

use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use async_stream::try_stream;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::time::timeout;
use veloce_proto::{ContentPart, Message, Reasoning, Role, Usage};

use crate::{Chunk, ChunkStream, Provider, Request};

/// Variables removed from the environment of `claude`: with them it would bill
/// an API key instead of using the subscription it is signed in with.
pub const CLAUDE_HIDDEN_ENV: [&str; 2] = ["ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN"];

/// Longest silence accepted from the program.
const IDLE: Duration = Duration::from_secs(300);

/// Explains the layout of [`input`] when there is more than one message.
const HISTORY_PREAMBLE: &str = "The conversation so far follows, one <veloce:...> element per \
     entry. Reply with the next assistant message only: its plain content, without any veloce \
     element.";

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
    #[error("{}", veloce_i18n::t!("claude.io", error = .0))]
    Io(#[from] std::io::Error),
}

pub struct ClaudeCode {
    command: String,
    workdir: PathBuf,
}

impl ClaudeCode {
    /// `workdir` is a private empty directory, created on use.
    pub fn new(command: &str, workdir: PathBuf) -> Self {
        Self {
            command: command.to_owned(),
            workdir,
        }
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
fn escape(text: &str) -> String {
    text.replace("<veloce:", "<veloce_:")
        .replace("</veloce:", "</veloce_:")
}

fn element(tag: &str, attributes: &str, content: &str) -> String {
    format!("<veloce:{tag}{attributes}>\n{content}\n</veloce:{tag}>")
}

/// The whole history as one user message.
///
/// `--input-format stream-json` answers every user message it reads, and replayed
/// assistant turns and tool results do not survive reliably, so a history is
/// written out as text, one content block per entry: a longer history then keeps
/// the same prefix, which the prompt cache can reuse.
fn input(messages: &[Message]) -> Value {
    let block = |text: String| json!({"type": "text", "text": text});
    let content: Vec<Value> = match messages {
        [only] if only.role == Role::User => vec![block(only.plain_text())],
        _ => std::iter::once(HISTORY_PREAMBLE.to_owned())
            .chain(messages.iter().flat_map(entries))
            .map(block)
            .collect(),
    };
    json!({"type": "user", "message": {"role": "user", "content": content}})
}

fn entries(message: &Message) -> Vec<String> {
    let mut out = Vec::new();
    let mut assistant = Vec::new();
    for part in &message.content {
        match part {
            ContentPart::Text { text } if text.is_empty() => {}
            ContentPart::Text { text } if message.role == Role::Assistant => {
                assistant.push(escape(text));
            }
            ContentPart::Text { text } => out.push(element("user", "", &escape(text))),
            ContentPart::ToolCall(call) => assistant.push(element(
                "tool_call",
                &format!(" id=\"{}\" name=\"{}\"", call.id, call.name),
                &escape(&call.arguments.to_string()),
            )),
            ContentPart::ToolResult {
                call_id,
                content,
                is_error,
            } => out.push(element(
                "tool_result",
                &format!(" call_id=\"{call_id}\" is_error=\"{is_error}\""),
                &escape(content),
            )),
            // Signed for the API call that produced it: it cannot be replayed.
            ContentPart::Reasoning(_) => {}
        }
    }
    if !assistant.is_empty() {
        out.push(element("assistant", "", &assistant.join("\n")));
    }
    out
}

fn command(program: &str, workdir: &Path, system: &Path, request: &Request) -> Command {
    let mut command = Command::new(program);
    command
        .args(["-p", "--verbose", "--include-partial-messages"])
        .args(["--input-format", "stream-json"])
        .args(["--output-format", "stream-json"])
        .args(["--model", &request.model])
        .arg("--system-prompt-file")
        .arg(system)
        // No tools, MCP servers, hooks, CLAUDE.md, skills or settings. Not
        // `--bare`, which ignores the subscription.
        .args(["--tools", "", "--strict-mcp-config", "--safe-mode"])
        .args(["--setting-sources", "", "--disable-slash-commands"])
        .arg("--no-session-persistence")
        .current_dir(workdir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    for name in CLAUDE_HIDDEN_ENV {
        command.env_remove(name);
    }
    if let Some(max) = request.max_tokens {
        command.env("CLAUDE_CODE_MAX_OUTPUT_TOKENS", max.to_string());
    }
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

impl Provider for ClaudeCode {
    fn stream(&self, request: Request) -> ChunkStream {
        let (program, workdir) = (self.command.clone(), self.workdir.clone());
        Box::pin(try_stream! {
            let system = PromptFile::create(&workdir, &request.system).map_err(ClaudeError::Io)?;
            // Dropping the stream drops the child, which kills it.
            let mut child = command(&program, &workdir, &system.0, &request)
                .spawn()
                .map_err(|e| match e.kind() {
                    std::io::ErrorKind::NotFound => ClaudeError::Missing(program.clone()),
                    _ => ClaudeError::Io(e),
                })?;
            let (Some(mut stdin), Some(stdout), Some(mut stderr)) =
                (child.stdin.take(), child.stdout.take(), child.stderr.take())
            else {
                Err(ClaudeError::Io(std::io::ErrorKind::BrokenPipe.into()))?;
                return;
            };
            // Both on their own task, so that no full pipe blocks the reading.
            // A failed write shows up as the exit of the program.
            let line = format!("{}\n", input(&request.messages));
            tokio::spawn(async move { stdin.write_all(line.as_bytes()).await });
            let errors = tokio::spawn(async move {
                let mut bytes = Vec::new();
                let _ = stderr.read_to_end(&mut bytes).await;
                String::from_utf8_lossy(&bytes).trim().to_owned()
            });

            let mut lines = BufReader::new(stdout).lines();
            let mut thinking = String::new();
            let mut kind = String::new();
            let mut rejected = false;
            let mut done = None;

            while let Some(line) = timeout(IDLE, lines.next_line())
                .await
                .map_err(|_| ClaudeError::Silent)?
                .map_err(ClaudeError::Io)?
            {
                let Ok(data) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                match data["type"].as_str().unwrap_or_default() {
                    "stream_event" => {
                        let event = &data["event"];
                        let delta = &event["delta"];
                        if let Some(text) = delta["text"].as_str() {
                            yield Chunk::Text(text.to_owned());
                        }
                        if let Some(text) = delta["thinking"].as_str() {
                            thinking.push_str(text);
                        }
                        if event["type"] == "content_block_stop" && !thinking.is_empty() {
                            // Without signature: no other call can verify it.
                            let text = std::mem::take(&mut thinking);
                            yield Chunk::Reasoning(Reasoning { text, ..Reasoning::default() });
                        }
                    }
                    "assistant" => {
                        if let Some(error) = data["error"].as_str() {
                            kind = error.to_owned();
                        }
                    }
                    "rate_limit_event" => {
                        rejected = data["rate_limit_info"]["status"] == "rejected";
                    }
                    "result" => {
                        if data["is_error"] == true {
                            Err(failure(&data, &kind, rejected))?;
                        }
                        let stop_reason = data["stop_reason"].as_str().map(str::to_owned);
                        done = Some((usage(&data), stop_reason));
                        break;
                    }
                    _ => {}
                }
            }

            let Some((usage, stop_reason)) = done else {
                let status = child.wait().await.map_err(ClaudeError::Io)?;
                // A process left behind by the program could keep the pipe open.
                let detail = match timeout(Duration::from_secs(2), errors).await {
                    Ok(Ok(text)) => tail(&text, 500),
                    _ => String::new(),
                };
                Err(ClaudeError::Exited { status: status.to_string(), detail })?;
                return;
            };
            // Lets the program finish on its own before it is killed.
            tokio::spawn(async move { timeout(Duration::from_secs(10), child.wait()).await });
            yield Chunk::Done { usage, stop_reason };
        })
    }
}

/// Last `max` characters of a text.
fn tail(text: &str, max: usize) -> String {
    let skip = text.chars().count().saturating_sub(max);
    text.chars().skip(skip).collect()
}
