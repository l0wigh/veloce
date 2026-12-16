use std::process::Stdio;
use std::time::Duration;

use futures::future::{BoxFuture, FutureExt};
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncReadExt};
use veloce_policy::{Access, sandbox};
use veloce_proto::ToolDef;

use crate::{Call, Context, Tool, arg, def};

const TIMEOUT: Duration = Duration::from_secs(120);
const MAX_CAPTURE: usize = 1_000_000;

/// Tue tout le groupe de processus, même si le tour est interrompu.
struct Group(Option<u32>);

impl Drop for Group {
    fn drop(&mut self) {
        #[cfg(unix)]
        if let Some(pid) = self.0 {
            // SAFETY: `kill` n'a pas de précondition mémoire.
            unsafe { libc::kill(-(pid as i32), libc::SIGKILL) };
        }
    }
}

/// Lit jusqu'à la fin sans garder plus de `MAX_CAPTURE` octets.
async fn capture(mut pipe: impl AsyncRead + Unpin) -> String {
    let mut kept = Vec::new();
    let mut buf = [0; 8192];
    while let Ok(n @ 1..) = pipe.read(&mut buf).await {
        let room = MAX_CAPTURE.saturating_sub(kept.len());
        kept.extend_from_slice(&buf[..n.min(room)]);
    }
    String::from_utf8_lossy(&kept).into_owned()
}

pub struct Shell;

impl Tool for Shell {
    fn def(&self) -> ToolDef {
        def(
            "shell",
            "Run a shell command in the project folder.",
            json!({"command": {"type": "string"}}),
            &["command"],
        )
    }

    fn access(&self, args: &Value, _: &Context) -> Result<Access, String> {
        Ok(Access::Shell(arg(args, "command")?.trim().to_owned()))
    }

    fn run(&self, call: Call, context: Context) -> BoxFuture<'static, Result<String, String>> {
        async move {
            let line = arg(&call.args, "command")?.trim().to_owned();
            let mut child =
                sandbox::command(&line, &context.workspace, &context.private, call.mode)
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped())
                    .spawn()
                    .map_err(|e| e.to_string())?;
            let group = Group(child.id());
            let (Some(out), Some(err)) = (child.stdout.take(), child.stderr.take()) else {
                return Err("sortie de la commande indisponible".into());
            };
            let run = async { tokio::join!(child.wait(), capture(out), capture(err)) };
            let (status, out, err) = tokio::time::timeout(TIMEOUT, run)
                .await
                .map_err(|_| format!("timeout after {} s", TIMEOUT.as_secs()))?;
            drop(group);
            let status = status.map_err(|e| e.to_string())?;
            let text = format!("{out}{err}");
            if status.success() {
                Ok(text)
            } else {
                Err(format!("{status}\n{text}"))
            }
        }
        .boxed()
    }
}
