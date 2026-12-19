//! The MCP servers of a bot: their tools are read at the start of each turn,
//! started on demand by the shared [`Manager`].

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use veloce_i18n::t;
use veloce_mcp::{Manager, OAuthSpec, OAuthState, ServerSpec};
use veloce_tools::Tool;

use crate::config::Config;
use crate::mcp_config::{McpAuth, McpCwd, McpServer};

/// The servers a bot may use, and where they run.
#[derive(Clone)]
pub(crate) struct Servers {
    manager: Manager,
    list: Vec<(ServerSpec, PathBuf)>,
}

fn spec(name: &str, server: &McpServer, command: &str) -> ServerSpec {
    let mut spec = ServerSpec::new(name, command);
    spec.url = server.url.clone();
    spec.bearer_env = server.bearer_env.clone();
    spec.oauth = (server.auth == Some(McpAuth::Oauth)).then(|| OAuthSpec {
        client_id: server.client_id.clone(),
        client_secret_env: server.client_secret_env.clone(),
        scopes: server.scopes.clone(),
    });
    spec.args = server.args.clone();
    spec.env = server.env.clone();
    spec.env_from = server.env_from.clone();
    spec.timeout = Duration::from_secs(server.timeout_s());
    spec.max_output = usize::try_from(server.max_output()).unwrap_or(usize::MAX);
    spec.allow_tools = server.allow_tools.clone();
    spec.deny_tools = server.deny_tools.clone();
    spec
}

impl crate::team::Team {
    /// The HTTP server `name` that signs in by OAuth, as configured now. The
    /// error is for the human.
    pub fn oauth_server(&self, name: &str) -> Result<ServerSpec, String> {
        let config = self.config().map_err(|e| e.to_string())?;
        let server = config
            .mcp
            .get(name)
            .ok_or_else(|| format!("no MCP server named {name}"))?;
        if server.url.is_none() || server.auth != Some(McpAuth::Oauth) {
            return Err(format!("the server {name} does not sign in by OAuth"));
        }
        Ok(spec(name, server, ""))
    }
}

impl crate::team::Team {
    /// A declaration as the manager runs it, and the folder it runs in.
    pub fn mcp_spec(&self, name: &str, server: &McpServer) -> (ServerSpec, PathBuf) {
        let dir = match (server.cwd, &self.folder) {
            (McpCwd::Project, Some(folder)) => folder.clone(),
            _ => self.global.clone(),
        };
        (
            spec(name, server, server.command.as_deref().unwrap_or("")),
            dir,
        )
    }
}

impl Servers {
    /// `names` are the servers of the bot, already limited by its ceiling.
    /// `workspace` is the folder of the conversation, empty without one.
    pub fn new(
        manager: &Manager,
        config: &Config,
        names: &[String],
        global: &Path,
        workspace: &Path,
    ) -> Option<Self> {
        let mut servers = Self {
            manager: manager.clone(),
            list: Vec::new(),
        };
        for name in names {
            let Some(server) = config.mcp.get(name) else {
                continue;
            };
            match (&server.command, &server.url) {
                (Some(command), _) => {
                    let dir = match server.cwd {
                        McpCwd::Project if !workspace.as_os_str().is_empty() => workspace,
                        _ => global,
                    };
                    servers
                        .list
                        .push((spec(name, server, command), dir.to_path_buf()));
                }
                // The folder means nothing to an HTTP server.
                (None, Some(_)) => servers
                    .list
                    .push((spec(name, server, ""), global.to_path_buf())),
                (None, None) => {}
            }
        }
        (!servers.list.is_empty()).then_some(servers)
    }

    /// The tools of every server, started in parallel, and one line for each
    /// server that could not be reached. A failure never fails the rest.
    pub async fn tools(&self) -> (Vec<Arc<dyn Tool>>, Vec<String>) {
        let started = self.list.iter().map(|(spec, dir)| async move {
            // A server to sign in to is not started, and not offered, until
            // the human has signed in (again): the model must not insist.
            let result = match (&spec.oauth, self.manager.oauth_state(spec)) {
                (Some(_), OAuthState::NotConnected) => Err(t!("core.mcp.login")),
                (Some(_), OAuthState::Reconnect) => Err(t!("core.mcp.reconnect")),
                _ => self.manager.tools(spec, dir).await,
            };
            (spec.name.as_str(), result)
        });
        let mut tools: Vec<Arc<dyn Tool>> = Vec::new();
        let mut lines: Vec<String> = Vec::new();
        for (name, result) in futures::future::join_all(started).await {
            match result {
                Ok(listing) => {
                    // Names set aside are for `doctor` and `mcp.test`, not the thread.
                    tools.extend(
                        listing
                            .tools
                            .into_iter()
                            .map(|t| Arc::new(t) as Arc<dyn Tool>),
                    );
                }
                Err(error) => {
                    // The manager words it "MCP server x unavailable: reason".
                    let prefix = format!("MCP server {name} unavailable: ");
                    let reason = error.strip_prefix(&prefix).unwrap_or(&error);
                    lines.push(t!("core.mcp.unavailable", name = name, reason = reason));
                }
            }
        }
        (tools, lines)
    }
}
