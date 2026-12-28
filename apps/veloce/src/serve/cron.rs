//! The cron jobs of the bots: a watcher runs the due ones, and the `cron.*`
//! methods let an interface list, add, change, remove, enable and run them.

use std::sync::Arc;

use serde_json::Value;
use veloce_core::cron::TICK;
use veloce_core::hub::Hub;
use veloce_proto::{CronSpec, Overlap};

use super::rpc::{Client, Outcome, Params, reply, unknown};

/// Implemented methods of this module, announced by `server.hello`.
pub const METHODS: &[&str] = &[
    "cron.list",
    "cron.add",
    "cron.update",
    "cron.remove",
    "cron.enable",
    "cron.run",
];

pub async fn call(client: &mut Client, method: &str, p: Params<'_>) -> Outcome {
    let hub = client.server.hub.clone();
    match method {
        "cron.list" => {
            let bot = p.optional_text("bot")?;
            let jobs = hub.cronjobs()?;
            reply(match bot {
                Some(bot) => jobs
                    .into_iter()
                    .filter(|job| job.bot == bot)
                    .collect::<Vec<_>>(),
                None => jobs,
            })
        }
        "cron.add" => {
            let spec = CronSpec {
                name: p.text("name")?.to_owned(),
                schedule: p.text("schedule")?.to_owned(),
                prompt: p.text("prompt")?.to_owned(),
                conversation: p.optional_text("conversation")?.map(str::to_owned),
                title: p.optional_text("title")?.map(str::to_owned),
                enabled: p.parsed::<bool>("enabled")?.unwrap_or(true),
                catch_up: p.parsed::<bool>("catch_up")?.unwrap_or(false),
                on_overlap: p.parsed::<Overlap>("on_overlap")?.unwrap_or_default(),
            };
            reply(hub.add_cron_job(p.text("bot")?, spec)?)
        }
        "cron.update" => {
            // The hub keeps the name of the job and whether it runs.
            let spec = CronSpec {
                name: String::new(),
                schedule: p.text("schedule")?.to_owned(),
                prompt: p.text("prompt")?.to_owned(),
                conversation: p.optional_text("conversation")?.map(str::to_owned),
                title: p.optional_text("title")?.map(str::to_owned),
                enabled: true,
                catch_up: p.flag("catch_up")?,
                on_overlap: p.parsed::<Overlap>("on_overlap")?.unwrap_or_default(),
            };
            reply(hub.update_cron_job(p.text("id")?, spec)?)
        }
        "cron.remove" => {
            hub.remove_cron_job(p.text("id")?)?;
            reply(Value::Null)
        }
        "cron.enable" => reply(hub.set_cron_job_enabled(p.text("id")?, p.flag("enabled")?)?),
        "cron.run" => reply(hub.run_cron(p.text("id")?).await?),
        _ => unknown(method),
    }
}

/// Runs the due cron jobs every [`TICK`], until the hub is dropped. The loop
/// holds the hub weakly, so the watcher ends with the server; a job that
/// fails is logged and waits for its next occurrence, and no error kills the
/// loop.
///
/// No `Notice` carries the cron jobs: an interface learns of a run by asking
/// `cron.list` again.
pub fn watch(hub: &Arc<Hub>) {
    let hub = Arc::downgrade(hub);
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(TICK).await;
            let Some(hub) = hub.upgrade() else {
                return;
            };
            // A tick of its own: where panics unwind (debug builds, tests),
            // one that panics is logged and the next tick comes all the
            // same. A release build aborts on a panic, whatever is done here.
            let tick = tokio::spawn(async move { hub.run_due_crons().await });
            match tick.await {
                Ok(Ok(_)) => {}
                Ok(Err(e)) => eprintln!("due cron jobs not run: {e}"),
                Err(e) => eprintln!("due cron jobs not run: the tick failed: {e}"),
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use serde_json::json;
    use tokio::sync::{broadcast, mpsc};
    use veloce_core::Team;

    use super::super::Server;
    use super::*;

    /// A server of one bot `a`, its database open, in `home`.
    fn server(home: &Path) -> Arc<Server> {
        let _ = std::fs::remove_dir_all(home);
        std::fs::create_dir_all(home.join("bots")).unwrap();
        std::fs::write(
            home.join("config.toml"),
            "[providers.mock]\nkind = \"mock\"\n",
        )
        .unwrap();
        std::fs::write(
            home.join("bots/a.toml"),
            "name='a'\nprovider='mock'\nmodel='m'\n",
        )
        .unwrap();
        let mut team = Team::new(home.to_path_buf(), None, None);
        team.attachments = veloce_core::Attachments::new(home.join("cache"));
        team.open_store().unwrap();
        Arc::new(Server {
            hub: Arc::new(Hub::new(team)),
            token: String::new(),
            public_url: None,
            address: None,
            notices: broadcast::channel(1).0,
            push: super::super::push::Push::idle(),
            oauth: Default::default(),
            installs: Default::default(),
            signins: Default::default(),
            allowances: Default::default(),
            quotas: Default::default(),
            voice: crate::serve::voice::Voice::new().unwrap(),
            updates: super::super::updates::Updates::new(None, broadcast::channel(1).0),
        })
    }

    #[tokio::test]
    async fn cron_jobs_are_added_listed_enabled_and_removed() {
        let home = std::env::temp_dir().join(format!("veloce-cron-list-{}", std::process::id()));
        let server = server(&home);
        let mut client = Client::new(server, mpsc::channel(1).0, None);
        let mut ask = async |method: &str, params: Value| {
            call(&mut client, method, Params(&params))
                .await
                .map(|r| r.result)
                .map_err(|e| e.message)
        };
        // No job yet: an empty list, not an error.
        assert_eq!(ask("cron.list", json!({})).await.unwrap(), json!([]));
        // `cron.add` answers the job, with a first next run.
        let added = ask(
            "cron.add",
            json!({"bot": "a", "name": "n", "schedule": "*/5 * * * *", "prompt": "p"}),
        )
        .await
        .unwrap();
        assert_eq!(added["id"], json!("a/n"));
        assert_eq!(added["enabled"], json!(true));
        assert!(added["next_run"].is_number(), "{added}");
        // An id that exists is refused.
        assert!(
            ask(
                "cron.add",
                json!({"bot": "a", "name": "n", "schedule": "*/5 * * * *", "prompt": "p"}),
            )
            .await
            .is_err()
        );
        // The job is listed; the bot filter selects it.
        let listed = ask("cron.list", json!({})).await.unwrap();
        assert_eq!(listed.as_array().unwrap().len(), 1);
        let listed = ask("cron.list", json!({"bot": "a"})).await.unwrap();
        assert_eq!(listed.as_array().unwrap().len(), 1);
        assert_eq!(
            ask("cron.list", json!({"bot": "b"})).await.unwrap(),
            json!([])
        );
        // `cron.enable` answers the job as it is now.
        let disabled = ask("cron.enable", json!({"id": "a/n", "enabled": false}))
            .await
            .unwrap();
        assert_eq!(disabled["enabled"], json!(false));
        // `cron.update` changes the job, which stays disabled.
        let updated = ask(
            "cron.update",
            json!({"id": "a/n", "schedule": "0 9 * * *", "prompt": "q", "catch_up": true,
                "title": "Report ({date})"}),
        )
        .await
        .unwrap();
        assert_eq!(updated["schedule"], json!("0 9 * * *"));
        assert_eq!(updated["prompt"], json!("q"));
        assert_eq!(updated["catch_up"], json!(true));
        assert_eq!(updated["title"], json!("Report ({date})"));
        assert_eq!(updated["enabled"], json!(false));
        // `cron.remove` answers null, and the list is empty again.
        assert_eq!(
            ask("cron.remove", json!({"id": "a/n"})).await.unwrap(),
            Value::Null
        );
        assert_eq!(ask("cron.list", json!({})).await.unwrap(), json!([]));
        let _ = std::fs::remove_dir_all(&home);
    }

    #[tokio::test]
    async fn an_unknown_cron_method_is_refused() {
        let home = std::env::temp_dir().join(format!("veloce-cron-unknown-{}", std::process::id()));
        let server = server(&home);
        let mut client = Client::new(server, mpsc::channel(1).0, None);
        let params = json!({});
        let Err(err) = call(&mut client, "cron.nope", Params(&params)).await else {
            panic!("cron.nope was answered");
        };
        assert_eq!(err.message, "unknown method: cron.nope");
        let _ = std::fs::remove_dir_all(&home);
    }

    #[tokio::test]
    async fn the_cron_methods_are_announced_by_server_hello() {
        let home = std::env::temp_dir().join(format!("veloce-cron-hello-{}", std::process::id()));
        let server = server(&home);
        let mut client = Client::new(server, mpsc::channel(1).0, None);
        let params = json!({});
        let hello = super::super::system::call(&mut client, "server.hello", Params(&params))
            .await
            .map_err(|e| e.message)
            .unwrap();
        let capabilities = hello.result["capabilities"].as_array().unwrap();
        for method in METHODS {
            assert!(
                capabilities.contains(&json!(method)),
                "{method} is not announced"
            );
        }
        let _ = std::fs::remove_dir_all(&home);
    }
}
