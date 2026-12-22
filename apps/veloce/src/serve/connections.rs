//! `providers.status`, and `providers.install` which installs `claude` or `vibe`.
//!
//! `providers.install` is open to any authenticated client (a paired device,
//! the token, stdio), as everything that changes this server is: Veloce has no
//! owner device. It is refused to bots: no tool leads here, since the tools of
//! a bot run inside `veloce-core`, which does not know this server. Nothing
//! comes from the client but the name of a provider of type `claude-code` or
//! `mistral-vibe`: the URL, the program and the folder are fixed (`install.rs`). One installation
//! at a time.

use std::sync::Arc;

use anyhow::anyhow;
use serde_json::json;
use veloce_i18n::t;
use veloce_proto::InstallProgress;

use super::rpc::{Client, Outcome, Params, reply, unknown};
use super::{Notice, Server};
use crate::install::{self, Program};
use crate::providers;

/// Implemented methods of this module, announced by `server.hello`.
pub const METHODS: &[&str] = &["providers.status", "providers.install"];

pub async fn call(client: &mut Client, method: &str, p: Params<'_>) -> Outcome {
    let server = client.server.clone();
    let team = server.hub.team();
    match method {
        "providers.status" => {
            let config = team.config()?;
            let installing = server.installs.busy.running();
            let all = providers::statuses_with(
                &config,
                &team.global,
                installing,
                &server.allowances.home,
                Some(&server.allowances),
            )
            .await;
            reply(all)
        }
        "providers.install" => {
            let name = p.text("provider")?;
            let config = team.config()?;
            let Some(program) = config
                .providers
                .get(name)
                .and_then(|provider| Program::of_kind(provider.kind))
            else {
                return Err(anyhow!(t!("install.unsupported")).into());
            };
            let Some(running) = server.installs.busy.begin(program) else {
                return Err(anyhow!(t!("install.busy")).into());
            };
            let name = name.to_owned();
            tokio::spawn(install_and_tell(server, name, program, running));
            reply(json!({"started": true}))
        }
        _ => unknown(method),
    }
}

/// Runs the installation; every connection hears the lines and the end.
async fn install_and_tell(
    server: Arc<Server>,
    provider: String,
    program: Program,
    _running: install::Running,
) {
    let tell = |progress: InstallProgress| {
        // Nobody listening is not an error.
        let _ = server.notices.send(Notice::Install(progress));
    };
    let lines = |text: String| {
        tell(InstallProgress::Line {
            provider: provider.clone(),
            text,
        });
    };
    let outcome = install::run(server.installs.installer(program), false, lines).await;
    tell(match outcome {
        Ok(done) => InstallProgress::Done {
            provider: provider.clone(),
            text: done.message(program),
        },
        Err(e) => InstallProgress::Failed {
            provider: provider.clone(),
            text: format!("{e:#}"),
        },
    });
}

#[cfg(test)]
#[path = "connections_tests.rs"]
mod tests;
