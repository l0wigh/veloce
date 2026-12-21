//! Built-in tools. Each tool declares what it wants to do (`access`) before
//! acting (`run`), so that the policy decides in between.

mod files;
mod processes;
mod search;
mod shell;
#[cfg(test)]
mod testserver;
mod web;

pub use processes::{Doomed, Owner, Processes, Removal};
pub use search::DEFAULT as SEARCH_DEFAULT;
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
    /// The tool says it changes nothing (MCP `readOnlyHint`). It can only
    /// restrict, as in plan mode: it never allows anything.
    fn read_only(&self) -> bool {
        false
    }
    /// The tool comes from outside Veloce (an MCP server): plan mode only
    /// offers it when it is [`Self::read_only`].
    fn external(&self) -> bool {
        false
    }
    fn run(&self, call: Call, context: Context) -> BoxFuture<'static, Result<String, String>>;
}

/// Built-in tools matching the requested names, with the default web search.
pub fn builtins(names: &[String]) -> Result<Vec<Arc<dyn Tool>>, String> {
    builtins_with(names, search::DEFAULT)
}

/// Whether `[search] provider` names a provider, or `none`.
pub fn check_search_provider(name: &str) -> Result<(), String> {
    search::provider(name).map(|_| ())
}

/// Built-in tools matching the requested names. `search` is the provider of
/// `web_search`; with `none` that tool is left out.
pub fn builtins_with(names: &[String], search: &str) -> Result<Vec<Arc<dyn Tool>>, String> {
    let engine = search::provider(search)?;
    let mut tools: Vec<Arc<dyn Tool>> = Vec::new();
    for name in names {
        tools.push(match name.as_str() {
            "read" => Arc::new(files::Read),
            "write" => Arc::new(files::Write),
            "edit" => Arc::new(files::Edit),
            "glob" => Arc::new(files::Glob),
            "grep" => Arc::new(files::Grep),
            "shell" => Arc::new(shell::Shell),
            "http_fetch" => Arc::new(web::HttpFetch),
            "web_search" => match &engine {
                Some(provider) => Arc::new(search::WebSearch {
                    provider: provider.clone(),
                }),
                // `[search] provider = "none"`.
                None => continue,
            },
            other => return Err(format!("unknown tool: {other}")),
        });
    }
    Ok(tools)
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
    truncate_to(text, MAX_OUTPUT)
}

/// Like [`truncate`], for a size of `max` bytes.
pub fn truncate_to(text: String, max: usize) -> String {
    if text.len() <= max {
        return text;
    }
    let start = text.floor_char_boundary(max / 2);
    let end = text.ceil_char_boundary(text.len() - max / 2);
    format!(
        "{}\n[… {} bytes cut …]\n{}",
        &text[..start],
        end - start,
        &text[end..]
    )
}
