//! Drives `claude auth login`: the official program, unmodified, on pipes. It
//! prints a link, then either ends by itself (browser on the same machine) or
//! reads on its input the code that the human brings back.

use std::process::Stdio;
use std::time::Duration;

use reqwest::Url;
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWriteExt as _};
use tokio::process::Command;
use tokio::time::{Instant, sleep_until, timeout};
use veloce_proto::{SignInFailure, SignInStep};
use veloce_providers::{CLAUDE_HIDDEN_ENV, die_with_us};

use super::{Attempt, Stopped};

/// Longest waits for the program.
#[derive(Clone, Copy)]
struct Waits {
    /// From the start to the link.
    link: Duration,
    /// From the code to the end.
    end: Duration,
}

const WAITS: Waits = Waits {
    link: Duration::from_secs(60),
    end: Duration::from_secs(60),
};

/// Output kept of each stream: the rest is read and forgotten.
const KEPT: usize = 64 * 1024;
/// Longest wait for the last output of an ended program.
const DRAIN: Duration = Duration::from_secs(1);
/// What the program asks: it may come after the code was given, and tells
/// nothing of how it went.
const PROMPT: &str = "Paste code here if prompted >";
/// Longest `detail`, in characters.
const DETAIL: usize = 200;

/// The only places a sign-in link may lead to, with their subdomains.
const HOSTS: [&str; 3] = ["claude.ai", "claude.com", "anthropic.com"];

pub(super) async fn run(attempt: &mut Attempt) -> Result<(), Stopped> {
    drive(attempt, WAITS).await
}

/// The process group of the program, killed when dropped: what the program
/// started ends with it.
struct Group(Option<u32>);

impl Group {
    fn kill(&mut self) {
        let Some(id) = self.0.take() else { return };
        // The shell has `kill`: no dependency needed to signal a group.
        let _ = std::process::Command::new("/bin/sh")
            .args(["-c", "kill -s KILL -- \"-$1\"", "sh", &id.to_string()])
            .stderr(Stdio::null())
            .status();
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        self.kill();
    }
}

/// The end of one stream of the program.
#[derive(Default)]
struct Kept(Vec<u8>);

impl Kept {
    fn push(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
        if let Some(over) = self.0.len().checked_sub(KEPT).filter(|n| *n > 0) {
            // Whole lines only: half a link or code could not be masked.
            let cut = self.0[over..].iter().position(|b| *b == b'\n');
            let cut = cut.map_or(self.0.len(), |n| over + n + 1);
            self.0.drain(..cut);
        }
    }

    fn text(&self) -> String {
        plain(&String::from_utf8_lossy(&self.0))
    }
}

async fn drive(attempt: &mut Attempt, waits: Waits) -> Result<(), Stopped> {
    attempt.tell(SignInStep::Starting);
    let mut command = Command::new(&attempt.program);
    command
        .args(["auth", "login"])
        .current_dir(&attempt.workdir)
        // The interface opens the link, not the machine of the server.
        .env("BROWSER", "/bin/false")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    for name in CLAUDE_HIDDEN_ENV {
        command.env_remove(name);
    }
    #[cfg(unix)]
    command.process_group(0);
    die_with_us(&mut command);
    let broken = |detail: Option<String>| Stopped::new(SignInFailure::Broken, detail);
    let mut child = command.spawn().map_err(|e| broken(Some(e.to_string())))?;
    let mut group = Group(child.id());
    let (Some(mut stdin), Some(mut stdout), Some(mut stderr)) =
        (child.stdin.take(), child.stdout.take(), child.stderr.take())
    else {
        return Err(broken(None));
    };

    let (mut out, mut err) = (Kept::default(), Kept::default());
    let (mut out_open, mut err_open) = (true, true);
    let (mut a, mut b) = ([0u8; 4096], [0u8; 4096]);
    let mut link: Option<String> = None;
    let mut code: Option<String> = None;
    let mut deadline = Some(Instant::now() + waits.link);
    let status = loop {
        let until = deadline.unwrap_or_else(Instant::now);
        tokio::select! {
            read = stdout.read(&mut a), if out_open => match read {
                Ok(n) if n > 0 => out.push(&a[..n]),
                _ => out_open = false,
            },
            read = stderr.read(&mut b), if err_open => match read {
                Ok(n) if n > 0 => err.push(&b[..n]),
                _ => err_open = false,
            },
            status = child.wait() => break status,
            Some(given) = attempt.codes.recv(), if link.is_some() && code.is_none() => {
                // From here on, only what answers the code matters. The prompt
                // itself speaks of a code.
                (out, err) = (Kept::default(), Kept::default());
                // A program that left is told by its status.
                let line = format!("{given}\n");
                let _ = stdin.write_all(line.as_bytes()).await;
                let _ = stdin.flush().await;
                code = Some(given);
                deadline = Some(Instant::now() + waits.end);
            }
            () = sleep_until(until), if deadline.is_some() => {
                let reason = if code.is_some() {
                    SignInFailure::Broken
                } else {
                    SignInFailure::Unreachable
                };
                let said = said(&out, &err, link.as_deref(), code.as_deref());
                return Err(Stopped::new(reason, detail(&said)));
            }
        }
        if link.is_none()
            && let Some(found) = find_link(&out.text()).or_else(|| find_link(&err.text()))
        {
            let Some(url) = allowed(&found) else {
                return Err(broken(None));
            };
            attempt.tell(SignInStep::Waiting {
                url: url.clone(),
                user_code: None,
                wants_code: true,
                expires_at: None,
            });
            link = Some(url);
            deadline = None;
        }
    };
    // What it started may still hold the pipes.
    group.kill();
    let status = status.map_err(|e| broken(Some(e.to_string())))?;
    if status.success() {
        return Ok(());
    }
    let _ = timeout(DRAIN, async {
        tokio::join!(
            drain(&mut stdout, &mut out, out_open),
            drain(&mut stderr, &mut err, err_open)
        );
    })
    .await;
    let said = said(&out, &err, link.as_deref(), code.as_deref());
    Err(Stopped::new(reason(&said, code.is_some()), detail(&said)))
}

async fn drain(from: &mut (impl AsyncRead + Unpin), into: &mut Kept, open: bool) {
    let mut chunk = [0u8; 4096];
    if !open {
        return;
    }
    loop {
        match from.read(&mut chunk).await {
            Ok(n) if n > 0 => into.push(&chunk[..n]),
            _ => break,
        }
    }
}

/// `text` without terminal sequences nor control characters but line ends. An
/// unfinished sequence at the end is left out.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => match chars.next() {
                // CSI: up to its final byte.
                Some('[') => {
                    let _ = chars.find(|c| ('@'..='~').contains(c));
                }
                // OSC (the hyperlinks of a terminal): up to BEL or `ESC \`.
                Some(']') if chars.find(|c| matches!(c, '\u{7}' | '\u{1b}')) == Some('\u{1b}') => {
                    chars.next();
                }
                _ => {}
            },
            '\n' | '\r' => out.push('\n'),
            '\t' => out.push(' '),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// The first link of `text`, once something follows it: it may come in pieces.
fn find_link(text: &str) -> Option<String> {
    let start = ["https://", "http://"]
        .iter()
        .filter_map(|scheme| text.find(scheme))
        .min()?;
    let rest = &text[start..];
    let end = rest.find(char::is_whitespace)?;
    Some(rest[..end].to_owned())
}

fn allowed(link: &str) -> Option<String> {
    let url = Url::parse(link).ok()?;
    let host = url.host_str()?;
    let ours = HOSTS.iter().any(|allowed| {
        host.strip_suffix(allowed)
            .is_some_and(|sub| sub.is_empty() || sub.ends_with('.'))
    });
    let bare = url.username().is_empty() && url.password().is_none() && url.port().is_none();
    (url.scheme() == "https" && bare && ours).then(|| url.into())
}

/// What the program said, with the link and the code masked.
fn said(out: &Kept, err: &Kept, link: Option<&str>, code: Option<&str>) -> String {
    let mut text = format!("{}\n{}", out.text(), err.text()).replace(PROMPT, "");
    let mut secrets: Vec<String> = Vec::new();
    if let Some(code) = code {
        secrets.push(code.to_owned());
        // `code#state`: either half may be repeated alone.
        secrets.extend(code.split('#').filter(|p| p.len() >= 6).map(str::to_owned));
    }
    if let Some(url) = link.and_then(|l| Url::parse(l).ok()) {
        let values = url.query_pairs().map(|(_, v)| v.into_owned());
        secrets.extend(values.filter(|v| v.len() >= 8));
    }
    for secret in secrets {
        text = text.replace(&secret, "…");
    }
    text.lines()
        .map(|line| {
            line.split_whitespace()
                .map(|word| {
                    // A word this long could be a token.
                    if word.contains("://") || word.len() >= 24 {
                        "…"
                    } else {
                        word
                    }
                })
                .collect::<Vec<_>>()
                .join(" ")
        })
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn any(text: &str, words: &[&str]) -> bool {
    words.iter().any(|word| text.contains(word))
}

/// Why a program that ended with an error did so.
fn reason(said: &str, after_code: bool) -> SignInFailure {
    let said = said.to_lowercase();
    let network = [
        "enotfound",
        "econnrefused",
        "econnreset",
        "etimedout",
        "eai_again",
        "enetunreach",
        "getaddrinfo",
        "network error",
        "fetch failed",
        "unable to connect",
    ];
    let refused = ["invalid", "expired", "incorrect", "accepted"];
    if any(&said, &network) {
        SignInFailure::Unreachable
    } else if after_code && said.contains("code") && any(&said, &refused) {
        SignInFailure::CodeRefused
    } else {
        SignInFailure::Broken
    }
}

/// The most telling line of `said`.
fn detail(said: &str) -> Option<String> {
    let telling = ["error", "couldn't", "could not", "failed", "unable"];
    let lines = || said.lines().rev();
    let line = lines()
        .find(|line| any(&line.to_lowercase(), &telling))
        .or_else(|| lines().next())?;
    Some(line.chars().take(DETAIL).collect())
}

#[cfg(test)]
#[path = "claude_tests.rs"]
mod tests;
