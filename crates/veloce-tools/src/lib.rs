//! Built-in tools. Each tool declares what it wants to do (`access`) before
//! acting (`run`), so that the policy decides in between.

mod files;
mod processes;
mod shell;
mod web;

pub use processes::{Doomed, Owner, Processes, Removal};
pub use shell::{Limits, Monitor, Order, run as run_shell};

use std::path::PathBuf;
use std::sync::Arc;

use futures::future::BoxFuture;
use serde_json::{Value, json};
use veloce_policy::{Access, Checkpoints};
use veloce_proto::ToolDef;

/// Maximum size of a result returned to the model.
const MAX_OUTPUT: usize = 16_000;

#[derive(Debug, Clone)]
pub struct Context {
    /// Canonical path.
    pub workspace: PathBuf,
    /// Veloce directory, hidden from commands.
    pub private: PathBuf,
    pub checkpoints: Checkpoints,
    /// Longest lives of a `shell` command.
    pub limits: Limits,
}

/// Context of an allowed call.
#[derive(Debug, Clone)]
pub struct Call {
    pub args: Value,
    /// Groups the writes of a single turn.
    pub turn: String,
}

pub trait Tool: Send + Sync {
    fn def(&self) -> ToolDef;
    fn access(&self, args: &Value, context: &Context) -> Result<Access, String>;
    fn run(&self, call: Call, context: Context) -> BoxFuture<'static, Result<String, String>>;
}

/// Built-in tools matching the requested names.
pub fn builtins(names: &[String]) -> Result<Vec<Arc<dyn Tool>>, String> {
    names
        .iter()
        .map(|name| -> Result<Arc<dyn Tool>, String> {
            Ok(match name.as_str() {
                "read" => Arc::new(files::Read),
                "write" => Arc::new(files::Write),
                "edit" => Arc::new(files::Edit),
                "glob" => Arc::new(files::Glob),
                "grep" => Arc::new(files::Grep),
                "shell" => Arc::new(shell::Shell),
                "http_fetch" => Arc::new(web::HttpFetch),
                other => return Err(format!("unknown tool: {other}")),
            })
        })
        .collect()
}

fn def(name: &str, description: &str, properties: Value, required: &[&str]) -> ToolDef {
    ToolDef {
        name: name.into(),
        description: description.into(),
        schema: json!({"type": "object", "properties": properties, "required": required}),
    }
}

fn arg<'a>(args: &'a Value, name: &str) -> Result<&'a str, String> {
    args[name]
        .as_str()
        .ok_or_else(|| format!("argument `{name}` (string) required"))
}

/// Keeps the start and the end: errors often come last.
pub fn truncate(text: String) -> String {
    if text.len() <= MAX_OUTPUT {
        return text;
    }
    let start = text.floor_char_boundary(MAX_OUTPUT / 2);
    let end = text.ceil_char_boundary(text.len() - MAX_OUTPUT / 2);
    format!(
        "{}\n[… {} bytes cut …]\n{}",
        &text[..start],
        end - start,
        &text[end..]
    )
}
