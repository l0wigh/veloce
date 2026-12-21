//! The servers themselves: `mcp.list`, `get`, `save`, `test`, `delete` and
//! `enable`. `config.toml` and the bot files are written by `setup.rs`; the
//! values of secrets go to the env file and are never given back.

use std::collections::BTreeMap;
use std::sync::Arc;

use anyhow::{Result, anyhow};
use serde_json::{Value, json};
use veloce_core::config::{self, Config};
use veloce_core::mcp_config::{McpAuth, McpServer};
use veloce_i18n::t;
use veloce_mcp::{Manager, Options, Revocation};

use super::mcp::{TEST_DESCRIPTION, TEST_TIMEOUT, announce, state_of};
use super::rpc::{Outcome, Params, reply};
use super::{Server, bots};
use crate::setup;

/// The secrets of a request: `{VAR: value}`, strings only. Checked here, and
/// again where they are written.
fn secrets_of(p: &Params<'_>) -> Result<BTreeMap<String, String>> {
    let mut secrets = BTreeMap::new();
    match &p.0["secrets"] {
        Value::Null => {}
        Value::Object(map) => {
            for (var, key) in map {
                // No message quotes the value.
                let key = key.as_str().ok_or_else(|| anyhow!(t!("setup.key.bad")))?;
                secrets.insert(var.clone(), key.to_owned());
            }
        }
        _ => return Err(anyhow!("`secrets`: object or null")),
    }
    Ok(secrets)
}

fn declaration(p: &Params<'_>) -> Result<McpServer> {
    McpServer::from_json_strict(p.0["config"].clone())
        .map_err(|e| anyhow!(t!("setup.mcp.bad_config", error = e)))
}

fn transport(server: &McpServer) -> &'static str {
    if server.url.is_some() {
        "http"
    } else {
        "stdio"
    }
}

fn auth(server: &McpServer) -> &'static str {
    match (&server.auth, &server.bearer_env) {
        (Some(McpAuth::Oauth), _) => "oauth",
        (None, Some(_)) => "bearer",
        (None, None) => "none",
    }
}

/// The variables of a server and whether each has a value. Never the value.
fn variables(server: &McpServer) -> Vec<Value> {
    let mut seen: Vec<&str> = Vec::new();
    server
        .variables()
        .into_iter()
        .filter(|var| {
            let new = !seen.contains(var);
            seen.push(var);
            new
        })
        .map(|var| json!({"name": var, "set": config::secret(var).is_some()}))
        .collect()
}

/// The bots that name `server`, and whether each belongs to a project.
fn users(config: &Config, team: &veloce_core::Team, server: &str) -> Vec<Value> {
    config
        .bots
        .values()
        .filter(|bot| bot.mcp.iter().any(|s| s == server))
        .map(|bot| {
            let project = bots::of_project(config, team, &bot.name).unwrap_or(false);
            json!({"name": bot.name, "project": project})
        })
        .collect()
}

fn editable(name: &str, server: &McpServer, revision: Option<&String>) -> Value {
    json!({
        "name": name,
        // `[mcp.*]` is read from the global config only.
        "scope": "global",
        "transport": transport(server),
        "config": server,
        "secrets": variables(server),
        "revision": revision,
    })
}

async fn list(server: &Arc<Server>) -> Outcome {
    let team = server.hub.team();
    let config = team.config()?;
    let revisions = setup::mcp_revisions(&team.global)?;
    let mut out = Vec::new();
    for (name, declared) in &config.mcp {
        let mut entry = editable(name, declared, revisions.get(name));
        let state = state_of(server, name).await;
        if let (Some(entry), Some(state)) = (entry.as_object_mut(), state.as_object()) {
            entry.extend(
                state
                    .iter()
                    .filter(|(k, _)| *k != "name")
                    .map(|(k, v)| (k.clone(), v.clone())),
            );
            entry.insert("auth".into(), json!(auth(declared)));
            entry.insert(
                "target".into(),
                json!(declared.command.as_deref().or(declared.url.as_deref())),
            );
            entry.insert("bots".into(), json!(users(&config, team, name)));
        }
        out.push(entry);
    }
    reply(json!({"servers": out}))
}

fn get(server: &Arc<Server>, name: &str) -> Outcome {
    let team = server.hub.team();
    let config = team.config()?;
    let declared = config
        .mcp
        .get(name)
        .ok_or_else(|| anyhow!(t!("setup.mcp.unknown", name = name)))?;
    let revisions = setup::mcp_revisions(&team.global)?;
    reply(editable(name, declared, revisions.get(name)))
}

async fn save(server: &Arc<Server>, p: &Params<'_>) -> Outcome {
    let team = server.hub.team();
    let name = p.text("name")?;
    let declared = declaration(p)?;
    let secrets = secrets_of(p)?;
    let revision = p.optional_text("revision")?;
    let revision = setup::save_mcp(&team.global, name, &declared, &secrets, revision)?;
    // What was running restarts, with the new declaration, at its next use.
    team.mcp.stop(name).await;
    let mut saved = editable(name, &declared, Some(&revision));
    saved["secrets"] = json!(variables(&declared));
    announce(server, name, None).await;
    reply(saved)
}

fn revocation(done: Revocation) -> Value {
    match done {
        Revocation::Done => json!({"revocation": "done"}),
        Revocation::Unsupported => json!({"revocation": "unsupported"}),
        Revocation::Failed(why) => {
            json!({"revocation": "failed", "message": t!("web.oauth.revoke_failed", why = why)})
        }
    }
}

async fn delete(server: &Arc<Server>, name: &str) -> Outcome {
    let team = server.hub.team();
    // Before the table goes: the sign-in is revoked with what it was.
    let signed_in = team.oauth_server(name).ok();
    let cleaned = setup::delete_mcp(&team.global, team.project.as_deref(), name)?;
    server.oauth.forget(name);
    let mut answer = json!({"bots": cleaned, "revocation": "none"});
    match signed_in {
        Some(spec) => {
            let done = revocation(team.mcp.logout(&spec).await);
            if let (Some(answer), Some(done)) = (answer.as_object_mut(), done.as_object()) {
                answer.extend(done.clone());
            }
        }
        None => team.mcp.stop(name).await,
    }
    eprintln!("mcp {name}: deleted");
    announce(server, name, None).await;
    reply(answer)
}

fn enable(server: &Arc<Server>, p: &Params<'_>) -> Outcome {
    let team = server.hub.team();
    let (name, bot, on) = (p.text("server")?, p.text("bot")?, p.flag("on")?);
    setup::enable_mcp(&team.config()?, bot, name, on)?;
    let after = team.config()?;
    let list = after
        .bots
        .get(bot)
        .map(|b| b.mcp.clone())
        .unwrap_or_default();
    reply(json!({"bot": bot, "mcp": list}))
}

async fn test(server: &Arc<Server>, p: &Params<'_>) -> Outcome {
    let team = server.hub.team();
    let secrets = secrets_of(p)?;
    let (name, declared) = match (p.optional_text("name")?, &p.0["config"]) {
        (name, Value::Object(_)) => {
            let declared = declaration(p)?;
            (name.unwrap_or("test"), declared)
        }
        (Some(name), _) => {
            let config = team.config()?;
            let declared = config
                .mcp
                .get(name)
                .cloned()
                .ok_or_else(|| anyhow!(t!("setup.mcp.unknown", name = name)))?;
            (name, declared)
        }
        _ => return Err(anyhow!(t!("setup.mcp.draft")).into()),
    };
    setup::check_mcp_server(name, &declared)?;
    for (var, key) in &secrets {
        if !declared.variables().contains(&var.as_str()) {
            return Err(anyhow!(t!("setup.mcp.secret_unused", var = var)).into());
        }
        setup::check_key(var, key)?;
    }
    // A manager of its own: the values given here live in this closure only,
    // and the server it starts is not the one the bots use.
    let kept: BTreeMap<String, String> = secrets
        .into_iter()
        .map(|(var, key)| {
            let key = key.trim_matches([' ', '\t']).to_owned();
            (var, key)
        })
        .collect();
    let manager = Manager::new(Options::default(), move |var| {
        kept.get(var).cloned().or_else(|| config::secret(var))
    })
    .with_oauth_dir(team.global.join("mcp").join("oauth"));
    let (spec, dir) = team.mcp_spec(name, &declared);
    let listed = tokio::time::timeout(TEST_TIMEOUT, manager.tools(&spec, &dir)).await;
    manager.shutdown().await;
    let answer = match listed {
        Err(_) => {
            json!({"ok": false, "error": format!("no answer after {} s", TEST_TIMEOUT.as_secs())})
        }
        Ok(Err(error)) => json!({"ok": false, "error": error}),
        Ok(Ok(listing)) => {
            let tools: Vec<Value> = listing
                .tools
                .iter()
                .map(|tool| {
                    let description: String =
                        tool.description().chars().take(TEST_DESCRIPTION).collect();
                    json!({"name": tool.model_name(), "original": tool.original(),
                           "read_only": tool.is_read_only(), "description": description})
                })
                .collect();
            json!({
                "ok": true,
                "server": listing.server.as_ref().map(|(name, version)| json!({"name": name, "version": version})),
                "tools": tools,
                "tokens": listing.tokens(),
                "collisions": listing.warnings,
                "error": null,
            })
        }
    };
    reply(answer)
}

pub async fn call(server: &Arc<Server>, method: &str, p: Params<'_>) -> Option<Outcome> {
    Some(match method {
        "mcp.list" => list(server).await,
        "mcp.get" => match p.text("name") {
            Ok(name) => get(server, name),
            Err(e) => Err(e.into()),
        },
        "mcp.save" => save(server, &p).await,
        "mcp.test" => test(server, &p).await,
        "mcp.delete" => match p.text("name") {
            Ok(name) => delete(server, name).await,
            Err(e) => Err(e.into()),
        },
        "mcp.enable" => enable(server, &p),
        _ => return None,
    })
}
