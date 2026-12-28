//! Bots and providers. What comes from the network is checked here; the rest is
//! shared with the command line (`setup.rs`).

use std::time::Duration;

use crate::voice::catalog;
use anyhow::{Context as _, Result, bail, ensure};
use serde_json::{Value, json};
use veloce_core::config::{self, built_in_providers};
use veloce_core::{Config, Team};
use veloce_i18n::t;
use veloce_proto::{BotDetails, BotSpec, ProviderInfo};

use super::Notice;
use super::bot_merge::{Conflict, merge, pick};
use super::rpc::{CONFLICT, Client, Outcome, Params, RpcError, reply, unknown};
use crate::setup;

/// Implemented methods of this module, announced by `server.hello`.
pub const METHODS: &[&str] = &[
    "bot.list",
    "bot.broken",
    "bot.get",
    "bot.create",
    "bot.update",
    "bot.delete",
    "provider.list",
    "provider.models",
    "provider.set_key",
    "provider.add",
    "provider.remove",
];

pub async fn call(client: &mut Client, method: &str, p: Params<'_>) -> Outcome {
    let hub = client.server.hub.clone();
    let team = hub.team();
    match method {
        "bot.list" => reply(hub.bots()?),
        "bot.broken" => reply(hub.broken_bots()?),
        "bot.get" => reply(details(&team.config()?, team, p.text("bot")?)?),
        "bot.create" => reply(create(team, spec(p.0)?, p.optional_text("persona_text")?)?),
        "bot.update" => {
            let text = p.optional_text("persona_text")?;
            let updated = update(team, spec(p.0)?, text, Base::from(&p)?);
            reply(updated.map_err(|e| match e.downcast_ref::<Conflict>() {
                Some(Conflict(fields)) => RpcError {
                    code: CONFLICT,
                    message: e.to_string(),
                    data: Some(json!({"fields": fields})),
                },
                None => e.into(),
            })?)
        }
        "bot.delete" => {
            let data = p.flag("data")?;
            let ids = || {
                hub.conversations()
                    .ok()
                    .map(|all| all.into_iter().map(|c| c.id).collect())
            };
            let before = ids();
            let deleted = hub.delete_bot(p.text("bot")?, data).await;
            // Told even after a failure: the data goes first.
            let after = ids();
            let gone = gone(before, after);
            if !gone.is_empty() {
                let _ = client
                    .server
                    .notices
                    .send(Notice::ConversationsDeleted(gone));
            }
            reply(deleted?)
        }
        "provider.list" => reply(setup::provider_infos(&team.config()?)),
        "provider.models" => reply(models(&team.config()?, p.text("provider")?).await?),
        "provider.set_key" => {
            // The usual message for a missing parameter does not quote it.
            set_key(team, p.text("provider")?, p.text("key")?)?;
            reply(Value::Null)
        }
        "provider.add" => reply(add(
            team,
            p.text("name")?,
            p.text("kind")?,
            p.optional_text("base_url")?,
            p.optional_text("key_env")?,
        )?),
        "provider.remove" => {
            remove(team, p.text("provider")?)?;
            reply(Value::Null)
        }
        _ => unknown(method),
    }
}

/// Conversation ids lost between two readings; nothing when either failed.
fn gone(before: Option<Vec<i64>>, after: Option<Vec<i64>>) -> Vec<i64> {
    let (Some(before), Some(after)) = (before, after) else {
        return Vec::new();
    };
    before.into_iter().filter(|i| !after.contains(i)).collect()
}

fn spec(params: &Value) -> Result<BotSpec> {
    serde_json::from_value(params["spec"].clone())
        .map_err(|e| anyhow::anyhow!(t!("setup.web.bad_spec", error = e)))
}

/// Letters, digits, `-` and `_`: no name can leave its folder.
fn plain(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn model_name(model: &str) -> bool {
    !model.trim().is_empty() && model.len() <= 200 && !model.chars().any(char::is_control)
}

/// Declared by a project rather than by the global folder.
pub(super) fn of_project(config: &Config, team: &Team, name: &str) -> Result<bool> {
    Ok(!config.bot_file(name)?.starts_with(team.global.join("bots")))
}

fn details(config: &Config, team: &Team, name: &str) -> Result<BotDetails> {
    let spec = config.bot(name)?.clone();
    // A missing persona file must not prevent fixing the bot.
    let persona_text = spec
        .persona
        .is_some()
        .then(|| config.persona(&spec).ok())
        .flatten();
    Ok(BotDetails {
        project: of_project(config, team, name)?,
        spec,
        persona_text,
    })
}

/// Longest role, in characters: it is written after the name.
const ROLE_MAX: usize = 40;

/// Nothing written as an empty text, no spaces around, no tool twice.
fn tidy(mut spec: BotSpec) -> BotSpec {
    for text in [
        &mut spec.light_model,
        &mut spec.judge_model,
        &mut spec.voice,
        &mut spec.role,
    ] {
        *text = text.take().filter(|text| !text.is_empty());
    }
    spec.role = spec
        .role
        .map(|role| role.trim().to_owned())
        .filter(|role| !role.is_empty());
    let mut tools: Vec<String> = Vec::new();
    for tool in std::mem::take(&mut spec.tools) {
        if !tools.contains(&tool) {
            tools.push(tool);
        }
    }
    spec.tools = tools;
    spec
}

/// Checks what a definition holds, and tidies it.
fn check(config: &Config, spec: BotSpec) -> Result<BotSpec> {
    let spec = tidy(spec);
    ensure!(
        config.providers.contains_key(&spec.provider),
        t!("app.bot.unknown_provider", provider = spec.provider)
    );
    ensure!(model_name(&spec.model), t!("setup.web.bad_model"));
    for side in [&spec.light_model, &spec.judge_model] {
        ensure!(
            side.as_deref().is_none_or(model_name),
            t!("setup.web.bad_model")
        );
    }
    if let Some(persona) = &spec.persona {
        ensure!(plain(persona), t!("setup.web.bad_persona"));
    }
    ensure!(
        spec.max_tokens != Some(0),
        t!("setup.web.bad_number", field = "max_tokens")
    );
    ensure!(
        spec.context_window != Some(0),
        t!("setup.web.bad_number", field = "context_window")
    );
    if let Some(voice) = &spec.voice {
        ensure!(
            catalog::voice(voice).is_some(),
            t!("voice.unknown_voice", name = voice)
        );
    }
    if let Some(role) = &spec.role {
        ensure!(
            role.chars().count() <= ROLE_MAX && !role.chars().any(char::is_control),
            t!("setup.web.bad_role", max = ROLE_MAX)
        );
    }
    if let Some(look) = &spec.appearance {
        ensure!(
            look.check().is_ok(),
            t!("setup.web.bad_appearance", why = look.check().unwrap_err())
        );
    }
    // Unlike the command line, `none` is not a word here: an empty list is.
    for tool in &spec.tools {
        ensure!(
            setup::TOOLS.contains(&tool.as_str()),
            t!(
                "setup.unknown_tool",
                tool = tool,
                choices = setup::TOOLS.join(", ")
            )
        );
    }
    Ok(spec)
}

fn create(team: &Team, spec: BotSpec, persona_text: Option<&str>) -> Result<BotDetails> {
    let config = team.config()?;
    let name = spec.name.clone();
    ensure!(
        plain(&name) && name.len() <= 64 && name.starts_with(|c: char| c.is_ascii_alphanumeric()),
        t!("setup.web.bad_name")
    );
    config.readable(&name)?;
    ensure!(
        !config.bots.contains_key(&name),
        t!("setup.exists", name = name)
    );
    let mut spec = check(&config, spec)?;
    ensure!(spec.parent.is_none(), t!("setup.web.parent"));
    // Written here, a job would wait for the next start to be known: they are
    // added through `cron.add`, which checks and records them at once.
    ensure!(
        spec.cron.is_empty(),
        "a bot is created without cron jobs: add them with `cron.add`"
    );
    // A persona of another bot can be shared; otherwise the bot has its own.
    let shared = match (&spec.persona, persona_text) {
        (Some(persona), None) if *persona != name => {
            config.persona(&spec)?;
            true
        }
        _ => {
            spec.persona = Some(name.clone());
            false
        }
    };
    let root = team.project.as_ref().unwrap_or(&team.global);
    let own = root.join("personas").join(format!("{name}.md"));
    ensure!(!own.exists(), t!("setup.web.persona_taken", name = name));
    setup::create_bot(team, &config, &spec, persona_text.unwrap_or_default())?;
    if shared {
        // The empty file written along with the bot is of no use.
        std::fs::remove_file(own)?;
    }
    details(&team.config()?, team, &name)
}

/// What the sender had read before changing it: with it, what it did not change
/// stays as it is now.
struct Base<'a> {
    spec: BotSpec,
    persona_text: Option<&'a str>,
}

impl<'a> Base<'a> {
    fn from(p: &Params<'a>) -> Result<Option<Self>> {
        let persona_text = p.optional_text("base_persona_text")?;
        Ok(match &p.0["base"] {
            Value::Null => None,
            base => Some(Self {
                spec: serde_json::from_value(base.clone())
                    .map_err(|e| anyhow::anyhow!(t!("setup.web.bad_spec", error = e)))?,
                persona_text,
            }),
        })
    }
}

fn update(
    team: &Team,
    spec: BotSpec,
    mut persona_text: Option<&str>,
    base: Option<Base>,
) -> Result<BotDetails> {
    // From the reading to the writing: another window may be saving too.
    let _lock = config::bot_files();
    let config = team.config()?;
    let name = spec.name.clone();
    let old = config.bot(&name)?.clone();
    ensure!(
        !of_project(&config, team, &name)?,
        t!("setup.web.project", name = name)
    );
    // With a base, checked once merged: what the sender only sent back may name
    // a provider that is gone since.
    let mut spec = match &base {
        Some(_) => tidy(spec),
        None => check(&config, spec)?,
    };
    ensure!(
        spec.parent.is_none() || spec.parent == old.parent,
        t!("setup.web.parent")
    );
    // Models of the previous provider mean nothing to the new one.
    let read = base.as_ref().map_or(&old, |base| &base.spec);
    if spec.provider != read.provider {
        if spec.light_model == read.light_model {
            spec.light_model = None;
        }
        if spec.judge_model == read.judge_model {
            spec.judge_model = None;
        }
        if spec.context_window == read.context_window {
            spec.context_window = None;
        }
    }
    if let Some(base) = &base {
        let (merged, mut conflicts) = merge(&base.spec, &spec, &old);
        if let Some(text) = persona_text {
            let now = match old.persona {
                Some(_) => config.persona(&old).unwrap_or_default(),
                None => String::new(),
            };
            let (read, text) = (base.persona_text.unwrap_or_default().trim(), text.trim());
            match pick(read, text, now.trim()) {
                None if !conflicts.contains(&"persona") => conflicts.push("persona"),
                None => {}
                // Not touched here: it stays as it is now.
                Some(_) if text == read => persona_text = None,
                Some(_) => {}
            }
        }
        if !conflicts.is_empty() {
            return Err(Conflict(conflicts).into());
        }
        spec = check(&config, merged)?;
    }
    spec.parent = old.parent.clone();
    ensure!(
        spec.parent.is_none() || !spec.can_create_bots,
        t!("setup.web.child", name = name)
    );
    // Sent back unchanged, a text is not written: a shared persona stays shared.
    let current = config
        .persona(&spec)
        .ok()
        .filter(|_| spec.persona.is_some());
    let text = persona_text.filter(|text| current.as_deref() != Some(text.trim()));
    if text.is_none() && spec.persona.is_some() {
        config.persona(&spec)?;
    }
    // The cron jobs of a bot change through `cron.*` alone: sent back by an
    // editor opened before a job was added, the list would erase it.
    spec.cron = config.stored_bot(&name)?.cron;
    config.update_bot(&spec, text)?;
    details(&team.config()?, team, &name)
}

pub(super) async fn models(config: &Config, provider: &str) -> Result<Vec<String>> {
    setup::known(config, provider)?;
    let var = config.providers[provider].api_key_env.as_deref();
    let key = var.and_then(config::secret);
    if var.is_some() && key.is_none() {
        bail!(t!("setup.key.missing", provider = provider));
    }
    let listed = tokio::time::timeout(Duration::from_secs(20), config.models(provider)).await;
    let error = match listed {
        Ok(Ok(models)) => return Ok(models),
        Ok(Err(e)) => e.to_string(),
        Err(e) => e.to_string(),
    };
    // A provider may quote the key it refuses.
    let error = key.map_or_else(|| error.clone(), |key| error.replace(&key, "***"));
    bail!(t!(
        "setup.provider.no_models",
        provider = provider,
        error = error
    ))
}

fn set_key(team: &Team, provider: &str, key: &str) -> Result<()> {
    let config = team.config()?;
    setup::known(&config, provider)?;
    let var = config.providers[provider]
        .api_key_env
        .as_deref()
        .with_context(|| t!("setup.key.not_needed", provider = provider))?;
    setup::store_key(&team.global, var, key)?;
    Ok(())
}

/// An `http` or `https` address without credentials.
fn address(url: &str) -> bool {
    let url = url.trim();
    !url.chars().any(|c| c.is_control() || c.is_whitespace())
        && reqwest::Url::parse(url).is_ok_and(|u| {
            matches!(u.scheme(), "http" | "https")
                && u.host_str().is_some()
                && u.username().is_empty()
                && u.password().is_none()
        })
}

fn add(
    team: &Team,
    name: &str,
    kind: &str,
    base_url: Option<&str>,
    key_env: Option<&str>,
) -> Result<ProviderInfo> {
    let config = team.config()?;
    setup::check_provider(name, kind)?;
    ensure!(name.len() <= 64, t!("setup.provider.bad_name"));
    ensure!(
        !config.providers.contains_key(name) && !built_in_providers().contains_key(name),
        t!("setup.provider.taken", name = name)
    );
    let url = base_url.filter(|u| !u.trim().is_empty());
    ensure!(
        url.is_some() || kind != "openai",
        t!("setup.provider.bad_url")
    );
    ensure!(url.is_none_or(address), t!("setup.provider.bad_url"));
    let key_env = match key_env {
        Some("") => None,
        given => Some(given.map_or_else(|| setup::default_key_env(name), str::to_owned)),
    };
    if let Some(var) = &key_env {
        // Naming another secret would send it to this address.
        let valid = var.ends_with("_API_KEY")
            && !var.starts_with(|c: char| c.is_ascii_digit())
            && var.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            && !["LD_", "DYLD_", "VELOCE_"]
                .iter()
                .any(|p| var.starts_with(p))
            && !config
                .providers
                .values()
                .any(|p| p.api_key_env.as_ref() == Some(var));
        ensure!(valid, t!("setup.provider.bad_key_env"));
    }
    let custom = setup::Custom {
        name: name.to_owned(),
        url: url.map(str::to_owned),
        kind: kind.to_owned(),
        no_key: key_env.is_none(),
        key_env,
        session_header: None,
    };
    setup::declare_provider(&team.global, &custom)?;
    setup::provider_info(&team.config()?, name)
        .with_context(|| t!("app.bot.unknown_provider", provider = name))
}

fn remove(team: &Team, name: &str) -> Result<()> {
    ensure!(
        !built_in_providers().contains_key(name),
        t!("setup.provider.built_in_web", name = name)
    );
    setup::undeclare_provider(&team.config()?, &team.global, name)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;

    use serde_json::json;
    use veloce_core::hub::Hub;

    use super::super::Server;
    use super::*;

    fn client(test: &str) -> (Client, PathBuf) {
        let home = std::env::temp_dir().join(format!("veloce-bots-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(
            home.join("config.toml"),
            "[providers.mock]\nkind = \"mock\"\n",
        )
        .unwrap();
        let cache = home.join("cache");
        let mut team = Team::new(home.clone(), None, None);
        team.attachments = veloce_core::Attachments::new(cache);
        team.open_store().unwrap();
        let server = Server {
            hub: Arc::new(Hub::new(team)),
            token: String::new(),
            public_url: None,
            address: None,
            notices: tokio::sync::broadcast::channel(1).0,
            push: super::super::push::Push::idle(),
            oauth: Default::default(),
            installs: Default::default(),
            signins: Default::default(),
            allowances: Default::default(),
            quotas: Default::default(),
            voice: crate::serve::voice::Voice::new().unwrap(),
            updates: super::super::updates::Updates::new(
                None,
                tokio::sync::broadcast::channel(1).0,
            ),
        };
        let out = tokio::sync::mpsc::channel(1).0;
        (Client::new(Arc::new(server), out, None), home)
    }

    async fn ask(client: &mut Client, method: &str, params: Value) -> Result<Value, String> {
        match call(client, method, Params(&params)).await {
            Ok(reply) => Ok(reply.result),
            Err(e) => Err(e.message),
        }
    }

    fn bot(name: &str) -> Value {
        json!({"name": name, "provider": "mock", "model": "mock", "tools": ["read", "read"]})
    }

    #[tokio::test]
    async fn a_role_is_tidied_and_checked() {
        let (mut client, home) = client("role");
        let c = &mut client;
        let mut spec = bot("a");
        spec["role"] = json!("  Lead Dev ");
        let made = ask(c, "bot.create", json!({"spec": spec})).await.unwrap();
        assert_eq!(made["spec"]["role"], "Lead Dev");
        let file = std::fs::read_to_string(home.join("bots/a.toml")).unwrap();
        assert!(file.contains("role = \"Lead Dev\""), "{file}");
        spec["role"] = json!("   ");
        let made = ask(c, "bot.update", json!({"spec": spec})).await.unwrap();
        assert!(made["spec"].get("role").is_none(), "{made}");
        for bad in ["x".repeat(41), "two\nlines".to_owned()] {
            spec["role"] = json!(bad);
            assert!(
                ask(c, "bot.update", json!({"spec": spec})).await.is_err(),
                "{bad}"
            );
        }
        spec["role"] = json!("é".repeat(40));
        assert!(ask(c, "bot.update", json!({"spec": spec})).await.is_ok());
        let _ = std::fs::remove_dir_all(home);
    }

    #[tokio::test]
    async fn a_voice_of_the_catalog_only_is_saved() {
        let (mut client, home) = client("voice");
        let c = &mut client;
        let mut spec = bot("a");
        spec["voice"] = json!("jean");
        let made = ask(c, "bot.create", json!({"spec": spec})).await.unwrap();
        assert_eq!(made["spec"]["voice"], "jean");
        let file = std::fs::read_to_string(home.join("bots/a.toml")).unwrap();
        assert!(file.contains("voice = \"jean\""), "{file}");
        for bad in ["nobody", "../estelle", "Jean"] {
            spec["voice"] = json!(bad);
            let refused = ask(c, "bot.update", json!({"spec": spec})).await;
            assert!(refused.unwrap_err().contains(bad), "{bad}");
        }
        spec["voice"] = json!("");
        let made = ask(c, "bot.update", json!({"spec": spec})).await.unwrap();
        assert!(made["spec"].get("voice").is_none(), "{made}");
        let _ = std::fs::remove_dir_all(home);
    }

    #[tokio::test]
    async fn bots_are_created_read_and_updated() {
        let (mut client, home) = client("crud");
        let c = &mut client;
        let made = json!({"spec": bot("a"), "persona_text": "Kind."});
        let made = ask(c, "bot.create", made).await.unwrap();
        assert_eq!(made["persona_text"], "Kind.");
        assert_eq!(made["spec"]["persona"], "a");
        assert_eq!(made["spec"]["tools"], json!(["read"]));
        assert_eq!(made["project"], false);
        assert!(
            ask(c, "bot.create", json!({"spec": bot("a")}))
                .await
                .is_err()
        );

        // A shared persona stays shared when its text comes back unchanged.
        let mut spec = bot("b");
        spec["persona"] = json!("a");
        ask(c, "bot.create", json!({"spec": spec})).await.unwrap();
        assert!(!home.join("personas/b.md").exists());
        spec["reasoning"] = json!("high");
        let same = json!({"spec": spec, "persona_text": "Kind."});
        let updated = ask(c, "bot.update", same).await.unwrap();
        assert_eq!(updated["spec"]["persona"], "a");
        assert_eq!(updated["spec"]["reasoning"], "high");
        assert_eq!(ask(c, "bot.get", json!({"bot": "b"})).await, Ok(updated));
        let own = json!({"spec": spec, "persona_text": "Curt."});
        let updated = ask(c, "bot.update", own).await.unwrap();
        assert_eq!(updated["spec"]["persona"], "b");
        assert_eq!(
            std::fs::read_to_string(home.join("personas/a.md")).unwrap(),
            "Kind."
        );
        std::fs::remove_dir_all(home).unwrap();
    }

    #[tokio::test]
    async fn two_windows_do_not_undo_each_other() {
        let (mut client, home) = client("windows");
        let c = &mut client;
        let mut made = bot("a");
        made["tools"] = json!(["read", "shell"]);
        let made = json!({"spec": made, "persona_text": "Kind."});
        let read = ask(c, "bot.create", made).await.unwrap();
        let base = &read["spec"];
        let send = |change: fn(&mut Value)| {
            let mut spec = base.clone();
            change(&mut spec);
            json!({"spec": spec, "base": base, "base_persona_text": "Kind."})
        };
        // One takes a right away and changes the personality.
        let mut first = send(|spec| spec["tools"] = json!(["read"]));
        first["persona_text"] = json!("Curt.");
        ask(c, "bot.update", first).await.unwrap();
        // The other, opened before, only names the role.
        let mut second = send(|spec| spec["role"] = json!("Dev"));
        second["persona_text"] = json!("Kind.");
        let now = ask(c, "bot.update", second).await.unwrap();
        assert_eq!(now["spec"]["tools"], json!(["read"]));
        assert_eq!(now["spec"]["role"], "Dev");
        assert_eq!(now["persona_text"], "Curt.");

        // Read when the bot had a provider that is gone since: not its change.
        let mut stale = send(|spec| {
            spec["provider"] = json!("gone");
            spec["max_tokens"] = json!(9);
        });
        stale["base"]["provider"] = json!("gone");
        let now = ask(c, "bot.update", stale).await.unwrap();
        assert_eq!(now["spec"]["provider"], "mock");
        assert_eq!(now["spec"]["max_tokens"], 9);
        // A change that is not valid is still refused.
        let bad = send(|spec| spec["provider"] = json!("nowhere"));
        assert!(ask(c, "bot.update", bad).await.is_err());

        // The same settings, changed another way: refused, nothing written.
        let files = || {
            ["bots/a.toml", "personas/a.md"]
                .map(|file| std::fs::read_to_string(home.join(file)).unwrap())
        };
        let before = files();
        let mut third = send(|spec| {
            spec["role"] = json!("Cook");
            spec["policy"] = json!("strict");
        });
        third["persona_text"] = json!("Loud.");
        let params = Params(&third);
        let Err(refused) = call(c, "bot.update", params).await else {
            panic!("accepted");
        };
        assert_eq!(refused.code, CONFLICT);
        assert_eq!(refused.data, Some(json!({"fields": ["role", "persona"]})));
        assert_eq!(files(), before);

        // Without `base`, as an older interface: the definition as sent.
        let mut whole = send(|spec| spec["role"] = json!("Cook"));
        whole.as_object_mut().unwrap().remove("base");
        let now = ask(c, "bot.update", whole).await.unwrap();
        assert_eq!(now["spec"]["role"], "Cook");
        assert_eq!(now["spec"]["tools"], json!(["read", "shell"]));
        assert_eq!(now["persona_text"], "Curt.");
        let _ = std::fs::remove_dir_all(home);
    }

    #[tokio::test]
    async fn the_cron_jobs_of_a_bot_change_through_cron_alone() {
        let (mut client, home) = client("cron");
        let c = &mut client;
        let job = json!({"name": "daily", "schedule": "0 9 * * *", "prompt": "Hi."});
        let mut spec = bot("a");
        spec["cron"] = json!([job]);
        let refused = ask(c, "bot.create", json!({"spec": spec})).await;
        assert!(refused.unwrap_err().contains("cron.add"));
        assert!(!home.join("bots/a.toml").exists());

        spec["cron"] = json!([]);
        ask(c, "bot.create", json!({"spec": spec})).await.unwrap();
        // A job added to the file after the editor was opened.
        let file = home.join("bots/a.toml");
        let mut text = std::fs::read_to_string(&file).unwrap();
        text.push_str("\n[[cron]]\nname = \"daily\"\nschedule = \"0 9 * * *\"\nprompt = \"Hi.\"\n");
        std::fs::write(&file, text).unwrap();

        // Sent back without it, or with another one: the file keeps its own.
        for sent in [
            json!([]),
            json!([{"name": "other", "schedule": "* * * * *", "prompt": "X"}]),
        ] {
            spec["cron"] = sent;
            spec["role"] = json!("Dev");
            let updated = ask(c, "bot.update", json!({"spec": spec})).await.unwrap();
            assert_eq!(updated["spec"]["cron"][0]["name"], "daily", "{updated}");
            assert_eq!(updated["spec"]["cron"].as_array().unwrap().len(), 1);
            assert_eq!(updated["spec"]["role"], "Dev");
            let text = std::fs::read_to_string(&file).unwrap();
            assert!(
                text.contains("name = \"daily\"") && !text.contains("other"),
                "{text}"
            );
        }
        std::fs::remove_dir_all(home).unwrap();
    }

    #[tokio::test]
    async fn subagent_is_accepted_at_creation_and_update() {
        let (mut client, home) = client("subagent");
        let c = &mut client;
        let mut spec = bot("a");
        spec["tools"] = json!(["read", "subagent"]);
        let made = ask(c, "bot.create", json!({"spec": spec})).await.unwrap();
        assert_eq!(made["spec"]["tools"], json!(["read", "subagent"]));
        spec["tools"] = json!(["subagent"]);
        let updated = ask(c, "bot.update", json!({"spec": spec})).await.unwrap();
        assert_eq!(updated["spec"]["tools"], json!(["subagent"]));
        std::fs::remove_dir_all(home).unwrap();
    }

    #[tokio::test]
    async fn what_comes_from_the_network_is_checked() {
        let (mut client, home) = client("checks");
        let c = &mut client;
        for (field, value) in [
            ("name", json!("../x")),
            ("name", json!("-x")),
            ("name", json!("")),
            ("persona", json!("../../etc/passwd")),
            ("tools", json!(["root"])),
            ("provider", json!("nowhere")),
            ("model", json!(" ")),
            ("parent", json!("lead")),
            ("reasoning", json!("huge")),
            ("unknown", json!(1)),
        ] {
            let mut spec = bot("x");
            spec[field] = value;
            let params = json!({"spec": spec});
            assert!(ask(c, "bot.create", params).await.is_err(), "{field}");
        }
        assert!(ask(c, "bot.get", json!({"bot": "../x"})).await.is_err());
        assert!(!home.join("bots").exists());

        // A child does not get to create bots, nor to change its creator.
        std::fs::create_dir_all(home.join("bots")).unwrap();
        let child = "name = \"c\"\nprovider = \"mock\"\nmodel = \"mock\"\nparent = \"lead\"\n";
        std::fs::write(home.join("bots/c.toml"), child).unwrap();
        for (field, value) in [("can_create_bots", json!(true)), ("parent", json!("other"))] {
            let mut spec = bot("c");
            spec[field] = value;
            let params = json!({"spec": spec});
            assert!(ask(c, "bot.update", params).await.is_err(), "{field}");
        }
        let kept = ask(c, "bot.update", json!({"spec": bot("c")})).await;
        assert_eq!(kept.unwrap()["spec"]["parent"], "lead");
        std::fs::remove_dir_all(home).unwrap();
    }

    fn look() -> Value {
        let row = |s: &str| s.to_owned();
        let mut grid = vec![row("............"); 12];
        grid[2] = row(".11111111...");
        grid[4] = row(".11.2..3.11.");
        json!({"body": "#10B981", "accent": "#f59e0b", "eyes": "#FFFFFF", "grid": grid})
    }

    #[tokio::test]
    async fn an_appearance_is_kept_with_the_bot() {
        let (mut client, home) = client("look");
        let c = &mut client;
        // Absent: nothing is written, nothing is sent back.
        let made = ask(c, "bot.create", json!({"spec": bot("plain")}))
            .await
            .unwrap();
        assert!(made["spec"].get("appearance").is_none());
        let text = std::fs::read_to_string(home.join("bots/plain.toml")).unwrap();
        assert!(!text.contains("appearance"), "{text}");

        let mut spec = bot("drawn");
        spec["appearance"] = look();
        let made = ask(c, "bot.create", json!({"spec": spec})).await.unwrap();
        assert_eq!(made["spec"]["appearance"], look());
        let got = ask(c, "bot.get", json!({"bot": "drawn"})).await.unwrap();
        assert_eq!(got["spec"]["appearance"], look());

        // Reset: sent without it, the bot goes back to the default.
        let again = ask(c, "bot.update", json!({"spec": bot("drawn")}))
            .await
            .unwrap();
        assert!(again["spec"].get("appearance").is_none());

        // A file written before the field existed still loads.
        let old = "name = \"old\"\nprovider = \"mock\"\nmodel = \"mock\"\n";
        std::fs::write(home.join("bots/old.toml"), old).unwrap();
        let got = ask(c, "bot.get", json!({"bot": "old"})).await.unwrap();
        assert!(got["spec"].get("appearance").is_none());
        std::fs::remove_dir_all(home).unwrap();
    }

    #[tokio::test]
    async fn a_wrong_appearance_is_refused() {
        let (mut client, home) = client("badlook");
        let c = &mut client;
        let wrong = |edit: &dyn Fn(&mut Value)| {
            let mut look = look();
            edit(&mut look);
            let mut spec = bot("x");
            spec["appearance"] = look;
            json!({"spec": spec})
        };
        let cases: [(&str, Value); 8] = [
            (
                "rows",
                wrong(&|l| {
                    l["grid"].as_array_mut().unwrap().pop();
                }),
            ),
            (
                "more rows",
                wrong(&|l| {
                    l["grid"]
                        .as_array_mut()
                        .unwrap()
                        .push("............".into());
                }),
            ),
            ("short", wrong(&|l| l["grid"][0] = "...".into())),
            ("long", wrong(&|l| l["grid"][0] = ".............".into())),
            ("cell", wrong(&|l| l["grid"][0] = "....9.......".into())),
            ("wide", wrong(&|l| l["grid"][0] = "é..........".into())),
            ("color", wrong(&|l| l["body"] = "red".into())),
            ("css", wrong(&|l| l["eyes"] = "#fff\";x".into())),
        ];
        for (what, params) in cases {
            assert!(ask(c, "bot.create", params).await.is_err(), "{what}");
        }
        let mut extra = bot("x");
        extra["appearance"] = look();
        extra["appearance"]["script"] = "x".into();
        assert!(ask(c, "bot.create", json!({"spec": extra})).await.is_err());
        assert!(ask(c, "bot.get", json!({"bot": "x"})).await.is_err());
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn project_bots_are_read_only() {
        let (client, home) = client("project");
        let project = home.join("repo/.veloce");
        std::fs::create_dir_all(project.join("bots")).unwrap();
        let text = "name = \"p\"\nprovider = \"mock\"\nmodel = \"mock\"\n";
        std::fs::write(project.join("bots/p.toml"), text).unwrap();
        let mut team = client.server.hub.team().clone();
        team.project = Some(project);
        let found = details(&team.config().unwrap(), &team, "p").unwrap();
        assert!(found.project);
        assert!(update(&team, found.spec, None, None).is_err());
        std::fs::remove_dir_all(home).unwrap();
    }

    #[tokio::test]
    async fn a_key_is_saved_privately_and_never_shown() {
        let (mut client, home) = client("key");
        let c = &mut client;
        let added = json!({"name": "bots-test", "kind": "openai",
                           "base_url": "http://127.0.0.1:1/v1"});
        let added = ask(c, "provider.add", added).await.unwrap();
        assert_eq!(added["key_env"], "BOTS_TEST_API_KEY");
        assert_eq!(added["has_key"], false);
        assert_eq!(added["builtin"], false);

        let env = home.join("env");
        for bad in [
            "sk-1\nLD_PRELOAD=x",
            "sk-1\r",
            "sk-1\n",
            "a b",
            "a\0b",
            "",
            "é",
        ] {
            let params = json!({"provider": "bots-test", "key": bad});
            let error = ask(c, "provider.set_key", params).await.unwrap_err();
            assert!(!error.contains("sk-1"), "{error}");
        }
        assert!(!env.exists());

        let params = json!({"provider": "bots-test", "key": " sk-secret "});
        assert_eq!(ask(c, "provider.set_key", params).await, Ok(Value::Null));
        assert_eq!(
            std::fs::read_to_string(&env).unwrap(),
            "BOTS_TEST_API_KEY=sk-secret\n"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&env).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        assert_eq!(
            config::secret("BOTS_TEST_API_KEY").as_deref(),
            Some("sk-secret")
        );
        let list = ask(c, "provider.list", Value::Null).await.unwrap();
        assert!(!list.to_string().contains("sk-secret"));
        assert!(!list.to_string().contains("\"mock\""));
        let params = json!({"provider": "bots-test"});
        let error = ask(c, "provider.models", params.clone()).await.unwrap_err();
        assert!(!error.contains("sk-secret"), "{error}");

        assert_eq!(ask(c, "provider.remove", params).await, Ok(Value::Null));
        let params = json!({"provider": "openai"});
        assert!(ask(c, "provider.remove", params).await.is_err());
        std::fs::remove_dir_all(home).unwrap();
    }

    #[tokio::test]
    async fn a_new_provider_cannot_take_what_is_not_its_own() {
        let (mut client, home) = client("add");
        let c = &mut client;
        let good = json!({"name": "p", "kind": "openai", "base_url": "https://example.org/v1"});
        for (field, value) in [
            ("name", json!("../p")),
            ("name", json!("openai")),
            ("kind", json!("mock")),
            ("base_url", json!("file:///etc/passwd")),
            ("base_url", json!("https://user:pw@example.org")),
            ("base_url", Value::Null),
            ("key_env", json!("OPENAI_API_KEY")),
            ("key_env", json!("LD_PRELOAD")),
            ("key_env", json!("GITHUB_TOKEN")),
            ("key_env", json!("A=B_API_KEY")),
        ] {
            let mut params = good.clone();
            params[field] = value;
            assert!(ask(c, "provider.add", params).await.is_err(), "{field}");
        }
        let mut keyless = good.clone();
        keyless["key_env"] = json!("");
        let added = ask(c, "provider.add", keyless).await.unwrap();
        assert_eq!(added["key_env"], Value::Null);
        assert!(ask(c, "provider.add", good).await.is_err());
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn only_conversations_gone_when_both_readings_succeed() {
        assert!(gone(Some(vec![1, 2, 3]), None).is_empty());
        assert!(gone(None, Some(vec![1, 2, 3])).is_empty());
        assert_eq!(gone(Some(vec![1, 2, 3]), Some(vec![1, 3])), vec![2]);
        assert!(gone(Some(vec![1, 2]), Some(vec![1, 2])).is_empty());
    }
}
