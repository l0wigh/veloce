use std::collections::VecDeque;
use std::process::Stdio;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use futures::future::{BoxFuture, FutureExt};
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::sync::Notify;
use tokio::time::Instant;
use veloce_policy::{Access, exec};
use veloce_proto::ToolDef;

use crate::{Call, Context, Tool, arg, def};

/// Longest life of a command without a `timeout`, waited for or not.
const FOREGROUND: Duration = Duration::from_secs(120);
const BACKGROUND: Duration = Duration::from_secs(1800);
/// Bytes kept of the start and of the end of each output.
const KEPT: usize = 32_000;
/// How long the output of a killed command is still read: a process that left
/// the group may hold the pipes open.
const DRAIN: Duration = Duration::from_secs(1);
/// How long what a finished command left running may still hold its output.
const LEFT: Duration = Duration::from_secs(3);

/// Longest `timeout` that a command may be given.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub foreground: Duration,
    pub background: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            foreground: Duration::from_secs(1800),
            background: Duration::from_secs(7200),
        }
    }
}

/// The arguments of a `shell` call.
#[derive(Debug, Clone)]
pub struct Order {
    pub command: String,
    pub timeout: Duration,
    /// `false`: in the background.
    pub wait: bool,
    /// It outlives the turn.
    pub keep: bool,
    /// A `timeout` was given.
    pub chosen: bool,
    /// It was longer than allowed.
    lowered: bool,
}

impl Order {
    pub fn parse(args: &Value, limits: Limits) -> Result<Self, String> {
        let command = arg(args, "command")?.trim().to_owned();
        let wait = match &args["wait"] {
            Value::Null => true,
            Value::Bool(wait) => *wait,
            _ => return Err("argument `wait` must be true or false".into()),
        };
        let keep = match &args["keep"] {
            Value::Null => false,
            Value::Bool(keep) => *keep,
            _ => return Err("argument `keep` must be true or false".into()),
        };
        if keep && !(args["wait"].is_null() && args["timeout"].is_null()) {
            return Err("`keep` goes with neither `wait` nor `timeout`".into());
        }
        let chosen = match &args["timeout"] {
            Value::Null => None,
            value => Some(
                value
                    .as_u64()
                    .filter(|s| *s > 0)
                    .ok_or("argument `timeout` must be a whole number of seconds, at least 1")?,
            ),
        };
        let (usual, longest) = if wait {
            (FOREGROUND, limits.foreground)
        } else {
            (BACKGROUND, limits.background)
        };
        let asked = chosen.map_or(usual, Duration::from_secs);
        Ok(Self {
            command,
            timeout: asked.min(longest),
            wait,
            keep,
            chosen: chosen.is_some(),
            lowered: chosen.is_some() && asked > longest,
        })
    }

    /// Told to the model when it does not get the time it asked for.
    pub fn note(&self) -> String {
        match self.lowered {
            true => format!(
                "[timeout lowered to {} s, the longest allowed]",
                self.timeout.as_secs()
            ),
            false => String::new(),
        }
    }
}

/// The start and the end of an output, in bounded memory.
#[derive(Default)]
struct Capture {
    start: Vec<u8>,
    end: VecDeque<u8>,
    /// Bytes lost between the two.
    cut: u64,
}

impl Capture {
    fn push(&mut self, bytes: &[u8]) {
        let room = (KEPT - self.start.len()).min(bytes.len());
        self.start.extend_from_slice(&bytes[..room]);
        self.end.extend(&bytes[room..]);
        let over = self.end.len().saturating_sub(KEPT);
        self.end.drain(..over);
        self.cut += over as u64;
    }

    fn text(&self) -> String {
        let (first, second) = self.end.as_slices();
        if self.cut == 0 {
            let all = [&self.start, first, second].concat();
            return String::from_utf8_lossy(&all).into_owned();
        }
        format!(
            "{}\n[… {} bytes cut …]\n{}",
            String::from_utf8_lossy(&self.start),
            self.cut,
            String::from_utf8_lossy(&[first, second].concat())
        )
    }
}

#[derive(Default)]
struct State {
    /// Standard output, then error.
    output: [Mutex<Capture>; 2],
    started: OnceLock<Instant>,
    /// How long it ran, once over.
    ran: OnceLock<Duration>,
    stop: Notify,
}

/// A look at a command while it runs, and the way to stop it.
#[derive(Clone, Default)]
pub struct Monitor(Arc<State>);

impl Monitor {
    /// The command ends as soon as it can, its output kept.
    pub fn stop(&self) {
        self.0.stop.notify_one();
    }

    pub fn is_over(&self) -> bool {
        self.0.ran.get().is_some()
    }

    /// Zero if it did not start.
    pub fn elapsed(&self) -> Duration {
        let running = || self.0.started.get().map(Instant::elapsed);
        self.0
            .ran
            .get()
            .copied()
            .or_else(running)
            .unwrap_or_default()
    }

    fn capture(&self, pipe: usize) -> std::sync::MutexGuard<'_, Capture> {
        self.0.output[pipe]
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub fn output(&self) -> String {
        let out = self.capture(0).text();
        out + &self.capture(1).text()
    }

    /// The last `lines` lines of each output.
    pub fn tail(&self, lines: usize) -> String {
        let mut tail = String::new();
        for pipe in 0..2 {
            let text = self.capture(pipe).text();
            let skipped = text.lines().count().saturating_sub(lines);
            for line in text.lines().skip(skipped) {
                tail.push_str(line);
                tail.push('\n');
            }
        }
        tail
    }
}

/// Kills the whole process group, even if the turn is interrupted.
pub(crate) struct Group(pub Option<u32>);

impl Group {
    pub(crate) fn kill(&self) {
        #[cfg(unix)]
        if let Some(pid) = self.0 {
            // SAFETY: `kill` has no memory precondition.
            unsafe { libc::kill(-(pid as i32), libc::SIGKILL) };
        }
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        self.kill();
    }
}

async fn read(mut pipe: impl AsyncRead + Unpin, monitor: &Monitor, to: usize) {
    let mut buf = [0; 8192];
    while let Ok(n @ 1..) = pipe.read(&mut buf).await {
        monitor.capture(to).push(&buf[..n]);
    }
}

/// Told to the model when the command left something running behind it.
const KILLED: &str = "[the command ended but left a program running, which was killed: end with \
                      `wait` for parallel work, use `keep`: true for a server]";
/// The same for a program that is not in its group any more.
const ESCAPED: &str = "[the command ended but left a detached program holding its output, which \
                       is no longer read: use `keep`: true for a server]";

/// Runs the command of `order` to its end, its `timeout` or a stop through
/// `monitor`. What it leaves running is killed. Dropping the future kills the command and what it started.
pub fn run(
    order: Order,
    context: Context,
    monitor: Monitor,
) -> BoxFuture<'static, Result<String, String>> {
    async move {
        let mut child = exec::command(&order.command, &context.workspace)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        let _ = monitor.0.started.set(Instant::now());
        // Declared after `child`: killed before the child is let go.
        let group = Group(child.id());
        let (Some(out), Some(err)) = (child.stdout.take(), child.stderr.take()) else {
            return Err("command output unavailable".into());
        };
        let mut reading = std::pin::pin!(async {
            tokio::join!(read(out, &monitor, 0), read(err, &monitor, 1));
        });
        let mut cut_short = std::pin::pin!(async {
            tokio::select! {
                () = tokio::time::sleep(order.timeout) => "timeout",
                () = monitor.0.stop.notified() => "stopped",
            }
        });
        let mut read_all = false;
        let ended = loop {
            tokio::select! {
                status = child.wait() => break Ok(status),
                () = &mut reading, if !read_all => read_all = true,
                why = &mut cut_short => break Err(why),
            }
        };
        // What it takes to end it does not count.
        let ran = monitor.elapsed();
        let mut note = "";
        if ended.is_err() {
            group.kill();
            // Also reaps the child.
            let _ = tokio::time::timeout(DRAIN, async {
                let _ = child.wait().await;
                if !read_all {
                    reading.await;
                }
            })
            .await;
        } else if !read_all {
            // Over, but something it started holds its output: it is not waited
            // for until the timeout, which would hide how the command ended.
            let held = tokio::select! {
                () = &mut reading => false,
                () = tokio::time::sleep(LEFT) => true,
                _ = &mut cut_short => true,
            };
            if held {
                group.kill();
                note = match tokio::time::timeout(DRAIN, reading).await {
                    Ok(()) => KILLED,
                    Err(_) => ESCAPED,
                };
            }
        }
        drop(group);
        let _ = monitor.0.ran.set(ran);
        let mut text = monitor.output();
        if !note.is_empty() {
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            text.push_str(note);
        }
        match ended {
            Err(why) => Err(format!("{why} after {} s\n{text}", ran.as_secs())),
            Ok(status) => {
                let status = status.map_err(|e| e.to_string())?;
                if status.success() {
                    Ok(text)
                } else {
                    Err(format!("{status}\n{text}"))
                }
            }
        }
    }
    .boxed()
}

pub struct Shell;

impl Tool for Shell {
    fn def(&self) -> ToolDef {
        def(
            "shell",
            "Run a shell command in the project folder. It is stopped after `timeout` seconds \
             (default 120, or 1800 with `wait` false), its output so far kept. With `wait`: false \
             you get a ticket at once and the result comes later: editing files while tests run \
             that way falsifies them. What it leaves running with `&` is killed: end with `wait` \
             for parallel work. With `keep`: true, alone, for a server: it goes on after your \
             turn (do not add `&`).",
            json!({
                "command": {"type": "string"},
                "timeout": {"type": "integer"},
                "wait": {"type": "boolean"},
                "keep": {"type": "boolean"},
            }),
            &["command"],
        )
    }

    fn access(&self, args: &Value, context: &Context) -> Result<Access, String> {
        // A bad value is refused before anyone is asked.
        let order = Order::parse(args, context.limits)?;
        Ok(match order.keep {
            true => Access::Keep(order.command),
            false => Access::Shell(order.command),
        })
    }

    /// Waited for: the background is the business of the turn.
    fn run(&self, call: Call, context: Context) -> BoxFuture<'static, Result<String, String>> {
        async move {
            let order = Order::parse(&call.args, context.limits)?;
            if order.keep {
                return Err("`keep` is not available here".into());
            }
            let note = order.note();
            let noted = |text: String| match note.as_str() {
                "" => text,
                _ => format!("{note}\n{text}"),
            };
            run(order, context, Monitor::default())
                .await
                .map(noted)
                .map_err(noted)
        }
        .boxed()
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use veloce_policy::Checkpoints;

    use super::*;

    fn context() -> Context {
        let workspace: PathBuf = std::env::temp_dir();
        Context {
            checkpoints: Checkpoints::new(&workspace, &workspace),
            private: workspace.clone(),
            workspace,
            limits: Limits {
                foreground: Duration::from_secs(5),
                background: Duration::from_secs(9),
            },
        }
    }

    async fn shell(args: Value) -> Result<String, String> {
        let call = Call {
            args,
            turn: "t".into(),
        };
        Shell.run(call, context()).await
    }

    #[test]
    fn the_time_is_the_one_chosen_within_the_limit() {
        let order = |args| Order::parse(&args, Limits::default());
        let plain = order(json!({"command": "x"})).unwrap();
        assert_eq!((plain.timeout.as_secs(), plain.wait), (120, true));
        assert!(!plain.chosen && plain.note().is_empty());
        let behind = order(json!({"command": "x", "wait": false})).unwrap();
        assert_eq!(behind.timeout.as_secs(), 1800);
        let long = order(json!({"command": "x", "timeout": 90_000})).unwrap();
        assert_eq!(long.timeout.as_secs(), 1800);
        assert!(long.note().contains("1800 s"));
        let behind = order(json!({"command": "x", "timeout": 5000, "wait": false})).unwrap();
        assert_eq!(behind.timeout.as_secs(), 5000);
        for bad in [json!(0), json!(-1), json!(1.5), json!("30")] {
            let refused = order(json!({"command": "x", "timeout": bad})).unwrap_err();
            assert!(refused.contains("`timeout`"), "{refused}");
        }
        assert!(order(json!({"command": "x", "wait": "no"})).is_err());
        // A low limit also bounds the defaults, without a word.
        let low = Limits {
            foreground: Duration::from_secs(5),
            background: Duration::from_secs(9),
        };
        let bounded = Order::parse(&json!({"command": "x"}), low).unwrap();
        assert_eq!(bounded.timeout.as_secs(), 5);
        assert!(bounded.note().is_empty());
    }

    #[tokio::test]
    async fn what_was_written_is_given_back_at_the_timeout() {
        // The grandchild of another session keeps the pipes open.
        let line = "echo early; echo wrong >&2; setsid sleep 4 & sleep 30";
        let start = std::time::Instant::now();
        let failed = shell(json!({"command": line, "timeout": 1}))
            .await
            .unwrap_err();
        assert_eq!(failed, "timeout after 1 s\nearly\nwrong\n");
        assert!(start.elapsed() < Duration::from_secs(4), "{failed}");
    }

    /// Whether the process whose number was written first in `text` is alive.
    fn alive(text: &str) -> bool {
        let pid: i32 = text.lines().next().unwrap().parse().unwrap();
        // SAFETY: `kill` has no memory precondition; 0 only asks.
        unsafe { libc::kill(pid, 0) == 0 }
    }

    #[tokio::test]
    async fn a_program_left_behind_does_not_hold_the_result() {
        let context = || Context {
            limits: Limits::default(),
            ..self::context()
        };
        for wait in [true, false] {
            let start = std::time::Instant::now();
            let args = json!({"command": "sleep 30 & echo $!; echo ok", "wait": wait});
            let order = Order::parse(&args, context().limits).unwrap();
            let monitor = Monitor::default();
            let text = run(order, context(), monitor.clone()).await.unwrap();
            assert!(start.elapsed() < Duration::from_secs(6));
            assert!(text.ends_with(&format!("\nok\n{KILLED}")), "{text}");
            assert!(monitor.elapsed() < Duration::from_secs(2));
            // Killed, then reaped by the first process.
            for _ in 0..100 {
                if !alive(&text) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            assert!(!alive(&text), "{text}");
        }
    }

    #[tokio::test]
    async fn a_program_left_behind_does_not_change_how_the_command_ended() {
        let failed = shell(json!({"command": "sleep 30 & printf no; exit 3"}))
            .await
            .unwrap_err();
        assert_eq!(failed, format!("exit status: 3\nno\n{KILLED}"));
        // Over before the timeout, which comes while its output is still held.
        let ended = shell(json!({"command": "sleep 30 & echo ok", "timeout": 1})).await;
        assert_eq!(ended.unwrap(), format!("ok\n{KILLED}"));
        // Out of reach: it is said, not claimed to be killed.
        let ended = shell(json!({"command": "setsid sleep 6 & echo ok", "timeout": 1})).await;
        assert_eq!(ended.unwrap(), format!("ok\n{ESCAPED}"));
    }

    #[tokio::test]
    async fn parallel_work_that_is_waited_for_is_whole() {
        let line = "(sleep 1; echo one) & (sleep 1; echo two >&2) & wait";
        assert_eq!(shell(json!({"command": line})).await.unwrap(), "one\ntwo\n");
        // Shortly after the end is not too late.
        let line = "(sleep 1; echo late) & echo early";
        let text = shell(json!({"command": line})).await.unwrap();
        assert_eq!(text, "early\nlate\n");
        // The output closed early: the end of the command is still waited for.
        let line = "exec >&- 2>&-; sleep 1; exit 4";
        let failed = shell(json!({"command": line})).await.unwrap_err();
        assert_eq!(failed, "exit status: 4\n");
    }

    #[tokio::test]
    async fn the_start_and_the_end_of_a_long_output_are_kept() {
        let line = "echo first; head -c 200000 /dev/zero | tr '\\0' x; echo; echo last";
        let text = shell(json!({"command": line})).await.unwrap();
        assert!(text.starts_with("first\n") && text.ends_with("last\n"));
        assert!(text.contains("bytes cut …]"));
        assert!(text.len() < 2 * KEPT + 100, "{}", text.len());
    }

    #[tokio::test]
    async fn a_command_is_read_while_it_runs_and_stopped() {
        let order = Order::parse(&json!({"command": "echo one; sleep 30"}), context().limits);
        let monitor = Monitor::default();
        let running = run(order.unwrap(), context(), monitor.clone());
        let look = async {
            while monitor.tail(5).is_empty() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            assert_eq!(monitor.tail(5), "one\n");
            assert!(!monitor.is_over());
            monitor.stop();
        };
        let (outcome, ()) = tokio::join!(running, look);
        assert_eq!(outcome.unwrap_err(), "stopped after 0 s\none\n");
        assert!(monitor.is_over());
    }
}
