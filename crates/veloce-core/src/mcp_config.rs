//! `[mcp.<name>]` of `config.toml`: the MCP servers a bot can be given.
//! Only the declaration and its checks are here; nothing connects.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use veloce_i18n::t;

/// Longest name of a server.
pub const NAME_MAX: usize = 24;
/// Longest wait for a tool call, in seconds.
pub const TIMEOUT_MAX: u64 = 600;
pub const TIMEOUT_DEFAULT: u64 = 120;
/// Largest answer given to the model, in bytes.
pub const OUTPUT_MAX: u64 = 100_000;
pub const OUTPUT_DEFAULT: u64 = 16_000;

/// Where a stdio server runs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum McpCwd {
    /// The folder of the conversation.
    #[default]
    Project,
    Global,
}

/// How an HTTP server is signed in to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum McpAuth {
    Oauth,
}

/// One `[mcp.<name>]` table. Secrets are never here, only the names of the
/// variables that hold them.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
pub struct McpServer {
    /// stdio transport: the program.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    /// Names of the variables passed on to the program.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub env_from: Vec<String>,
    /// Values that are not secret.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "McpCwd::is_default")]
    pub cwd: McpCwd,
    /// "Streamable HTTP" transport: the address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Name of the variable that holds a fixed token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bearer_env: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth: Option<McpAuth>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_secret_env: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scopes: Vec<String>,
    /// Seconds for a tool call (120 by default, 600 at most).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_s: Option<u64>,
    /// Bytes given to the model (16 000 by default, 100 000 at most).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_output: Option<u64>,
    /// Globs on the names the server gives its tools.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allow_tools: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deny_tools: Vec<String>,
}

impl McpCwd {
    fn is_default(&self) -> bool {
        *self == Self::Project
    }
}

impl McpServer {
    /// A declaration received from a client: unlike `config.toml`, which
    /// ignores what it does not know, a write is refused if a field is unknown.
    pub fn from_json_strict(value: serde_json::Value) -> Result<Self, String> {
        let mut unknown = Vec::new();
        let server = serde_ignored::deserialize(value, |path| unknown.push(path.to_string()))
            .map_err(|e: serde_json::Error| e.to_string())?;
        match unknown.first() {
            Some(field) => Err(t!(
                "core.config.unknown_field",
                field = field,
                section = "mcp"
            )),
            None => Ok(server),
        }
    }

    /// The keys of the declaration as TOML text (no table header): what
    /// goes under `[mcp.<name>]`.
    pub fn toml_text(&self) -> Result<String, String> {
        toml::to_string(self).map_err(|e| e.to_string())
    }

    /// Names of the variables that hold secrets or are passed on: the only
    /// ones the interface may give a value to.
    pub fn variables(&self) -> Vec<&str> {
        self.env_from
            .iter()
            .chain(&self.bearer_env)
            .chain(&self.client_secret_env)
            .map(String::as_str)
            .collect()
    }

    pub fn timeout_s(&self) -> u64 {
        self.timeout_s.unwrap_or(TIMEOUT_DEFAULT)
    }

    pub fn max_output(&self) -> u64 {
        self.max_output.unwrap_or(OUTPUT_DEFAULT)
    }

    /// Checks one declaration; the error is the reason, already worded.
    pub fn check(&self, name: &str) -> Result<(), String> {
        valid_server_name(name)?;
        let field = |field: &str, other: &str| t!("core.mcp.field", field = field, other = other);
        match (&self.command, &self.url) {
            (Some(_), Some(_)) | (None, None) => return Err(t!("core.mcp.transport")),
            (Some(command), None) => {
                if command.trim().is_empty() {
                    return Err(t!("core.mcp.transport"));
                }
                for (set, label) in [
                    (self.bearer_env.is_some(), "bearer_env"),
                    (self.auth.is_some(), "auth"),
                    (self.client_id.is_some(), "client_id"),
                    (self.client_secret_env.is_some(), "client_secret_env"),
                    (!self.scopes.is_empty(), "scopes"),
                ] {
                    if set {
                        return Err(field(label, "url"));
                    }
                }
            }
            (None, Some(url)) => {
                if !(url.starts_with("http://") || url.starts_with("https://"))
                    || url.chars().any(|c| c.is_control() || c.is_whitespace())
                {
                    return Err(t!("core.mcp.url"));
                }
                for (set, label) in [
                    (!self.args.is_empty(), "args"),
                    (!self.env_from.is_empty(), "env_from"),
                    (!self.env.is_empty(), "env"),
                ] {
                    if set {
                        return Err(field(label, "command"));
                    }
                }
                if self.bearer_env.is_some() && self.auth.is_some() {
                    return Err(t!("core.mcp.auth"));
                }
                if self.auth.is_none() {
                    for (set, label) in [
                        (self.client_id.is_some(), "client_id"),
                        (self.client_secret_env.is_some(), "client_secret_env"),
                        (!self.scopes.is_empty(), "scopes"),
                    ] {
                        if set {
                            return Err(t!("core.mcp.oauth_only", field = label));
                        }
                    }
                }
            }
        }
        for var in self
            .env_from
            .iter()
            .chain(&self.bearer_env)
            .chain(&self.client_secret_env)
            .chain(self.env.keys())
        {
            if !variable_name(var) {
                return Err(t!("core.mcp.variable", name = var));
            }
        }
        for (value, label, max) in [
            (self.timeout_s, "timeout_s", TIMEOUT_MAX),
            (self.max_output, "max_output", OUTPUT_MAX),
        ] {
            if value.is_some_and(|v| v == 0 || v > max) {
                return Err(t!("core.mcp.limit", field = label, max = max));
            }
        }
        Ok(())
    }
}

/// `[a-z0-9-]`, 24 characters at most. No `_`, so that `__` (which separates
/// the server from the tool in the name the model sees) cannot appear.
fn valid_server_name(name: &str) -> Result<(), String> {
    let ok = !name.is_empty()
        && name.len() <= NAME_MAX
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    ok.then_some(())
        .ok_or_else(|| t!("core.mcp.name", max = NAME_MAX))
}

fn variable_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(|c: char| c.is_ascii_digit())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}
