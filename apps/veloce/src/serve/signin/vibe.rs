//! Drives the delegated sign-in of `vibe-acp`: JSON-RPC, one message by line.
//! `authenticate` gives the link of the device flow, and a second one, with the
//! id of the attempt, answers when the page was validated.

use std::process::Stdio;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::process::{ChildStdin, ChildStdout, Command};
use tokio::time::timeout;
use veloce_proto::{SignInFailure, SignInStep};
use veloce_providers::{VIBE_HIDDEN_ENV, die_with_us};

use super::{Attempt, Stopped};

const METHOD: &str = "browser-auth-delegated";
/// Longest wait for the answer to the first two requests.
const ANSWER: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 60 });
/// Left to the program to tell by itself that its link expired.
const GRACE: Duration = Duration::from_millis(if cfg!(test) { 200 } else { 10_000 });
/// Longest line read from the program.
const MAX_LINE: u64 = 64 * 1024;
const MAX_DETAIL: usize = 200;

pub(super) async fn run(attempt: &mut Attempt) -> Result<(), Stopped> {
    attempt.tell(SignInStep::Starting);
    veloce_providers::vibe_prepare_home(&attempt.vibe_home).map_err(|e| broken(&e.to_string()))?;
    let mut command = Command::new(&attempt.program);
    command
        .current_dir(&attempt.workdir)
        .env("VIBE_HOME", &attempt.vibe_home)
        // No browser on the machine of veloce.
        .env("VIBE_CLI_OIDC_FLOW", "device")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    for name in VIBE_HIDDEN_ENV {
        command.env_remove(name);
    }
    die_with_us(&mut command);
    let mut child = command.spawn().map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => Stopped::new(SignInFailure::ProgramMissing, None),
        _ => broken(&e.to_string()),
    })?;
    let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
        return Err(broken("no pipe to vibe-acp"));
    };
    let mut rpc = Rpc {
        input,
        output: BufReader::new(output),
    };

    let initialize = json!({
        "protocolVersion": 1,
        "clientCapabilities": {"_meta": {METHOD: true}},
        "clientInfo": {"name": "veloce", "version": env!("CARGO_PKG_VERSION")},
    });
    let hello = timeout(ANSWER, rpc.ask(1, "initialize", initialize))
        .await
        .map_err(|_| broken("vibe-acp does not answer"))??;
    let offered = hello["authMethods"]
        .as_array()
        .is_some_and(|all| all.iter().any(|m| m["id"] == METHOD));
    if !offered {
        return Err(broken("this version of Vibe is too old to sign in here"));
    }

    let start = json!({"methodId": METHOD});
    let started = timeout(ANSWER, rpc.ask(2, "authenticate", start))
        .await
        .map_err(|_| Stopped::new(SignInFailure::Unreachable, None))??;
    let meta = &started["_meta"][METHOD];
    // Vibe answers with nothing when there is nothing to sign in to.
    if meta.is_null() && started.is_object() {
        return Ok(());
    }
    let Some(id) = meta["attemptId"].as_str() else {
        return Err(broken("vibe-acp gave no sign-in attempt"));
    };
    let link = ["verificationUriComplete", "verificationUri", "signInUrl"]
        .iter()
        .find_map(|key| meta[*key].as_str());
    let Some(url) = link.and_then(trusted) else {
        return Err(broken("vibe-acp gave no link to a page of Mistral"));
    };
    let user_code = meta["userCode"]
        .as_str()
        .filter(|c| c.len() <= 32 && c.chars().all(|c| c.is_ascii_graphic()))
        .map(str::to_owned);
    let expires_at = meta["expiresAt"]
        .as_str()
        .and_then(|date| chrono::DateTime::parse_from_rfc3339(date).ok())
        .map(|date| date.timestamp());
    attempt.tell(SignInStep::Waiting {
        url,
        user_code,
        wants_code: false,
        expires_at,
    });

    // The arguments go in `_meta`; without `action`, Vibe starts a new attempt.
    let complete = json!({
        "methodId": METHOD,
        "_meta": {"action": "complete", "attemptId": id},
    });
    let done = rpc.ask(3, "authenticate", complete);
    let done = match expires_at {
        // Without a date, the limit of `mod.rs` is the only one.
        None => done.await?,
        Some(end) => timeout(left(end) + GRACE, done)
            .await
            .map_err(|_| Stopped::new(SignInFailure::Expired, None))??,
    };
    if done["_meta"][METHOD]["status"] == "completed" {
        Ok(())
    } else {
        Err(broken("vibe-acp did not complete the sign-in"))
    }
}

struct Rpc {
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

impl Rpc {
    /// Sends a request and reads until its answer. Notifications and unreadable
    /// lines are skipped, requests of the program are refused.
    async fn ask(&mut self, id: u64, method: &str, params: Value) -> Result<Value, Stopped> {
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
            .await?;
        loop {
            let mut line = Vec::new();
            let read = (&mut self.output)
                .take(MAX_LINE)
                .read_until(b'\n', &mut line)
                .await
                .map_err(|e| broken(&e.to_string()))?;
            if read == 0 {
                return Err(broken("vibe-acp stopped"));
            }
            if read as u64 == MAX_LINE && !line.ends_with(b"\n") {
                return Err(broken("vibe-acp sent too long a line"));
            }
            let Ok(mut message) = serde_json::from_slice::<Value>(&line) else {
                continue;
            };
            if message.get("method").is_some() {
                if let Some(theirs) = message.get("id") {
                    let refused = json!({"jsonrpc": "2.0", "id": theirs,
                        "error": {"code": -32601, "message": "Method not found"}});
                    self.send(&refused).await?;
                }
            } else if message["id"] == id {
                return match message.get("error") {
                    Some(error) if !error.is_null() => Err(refusal(error)),
                    _ => Ok(message["result"].take()),
                };
            }
        }
    }

    async fn send(&mut self, message: &Value) -> Result<(), Stopped> {
        let line = format!("{message}\n");
        self.input
            .write_all(line.as_bytes())
            .await
            .map_err(|_| broken("vibe-acp stopped"))
    }
}

/// What an error of `vibe-acp` means. Its text is the only hint: the codes are
/// those of JSON-RPC.
fn refusal(error: &Value) -> Stopped {
    let message = error["message"].as_str().unwrap_or_default();
    // An unexpected exception only tells in `data.details`.
    let said = error["data"]["details"].as_str().unwrap_or(message);
    let lower = said.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| lower.contains(w));
    if has(&["expired", "timed out"]) {
        Stopped::new(SignInFailure::Expired, None)
    } else if has(&[
        "network",
        "connect",
        "unreachable",
        "could not reach",
        "resolve",
    ]) {
        Stopped::new(SignInFailure::Unreachable, None)
    } else {
        broken(said)
    }
}

/// `Broken` with a short text that holds no link, code nor token: words that
/// could be one are dropped.
fn broken(said: &str) -> Stopped {
    let secret = |word: &str| {
        word.contains("://")
            || word.contains("mistral.ai")
            || word.len() >= 24
            // A device code: capitals, digits and dashes.
            || (word.len() >= 8
                && word.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '-'))
    };
    let detail: String = said
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|word| !word.is_empty() && !secret(word))
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(MAX_DETAIL)
        .collect();
    Stopped::new(
        SignInFailure::Broken,
        Some(detail).filter(|d| !d.is_empty()),
    )
}

/// The link, if it is an https page of Mistral and nothing else.
fn trusted(link: &str) -> Option<String> {
    let url = reqwest::Url::parse(link).ok()?;
    let host = url.host_str()?;
    let ours = host == "mistral.ai" || host.ends_with(".mistral.ai");
    let bare = url.username().is_empty() && url.password().is_none() && url.port().is_none();
    (url.scheme() == "https" && ours && bare).then(|| url.into())
}

/// Time until a Unix time in seconds.
fn left(end: i64) -> Duration {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    Duration::from_secs(u64::try_from(end).unwrap_or(0)).saturating_sub(now)
}

#[cfg(test)]
#[path = "vibe_tests.rs"]
mod tests;
