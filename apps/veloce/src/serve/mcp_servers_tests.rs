//! `mcp.list`, `get`, `save`, `test`, `delete` and `enable`: the file before
//! and after, the revision, the secrets, the bots, the test connection.

use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};

use serde_json::{Value, json};
use tokio::sync::broadcast;
use veloce_core::Config;
use veloce_core::hub::Hub;
use veloce_core::team::Team;

use super::rpc::{Client, Params};
use super::{Notice, Server};

struct Fixture {
    client: Client,
    home: PathBuf,
    project: Option<PathBuf>,
    notices: broadcast::Receiver<Notice>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

const CONFIG: &str = "# my own notes\n\
lang = \"en\"\n\
\n\
# the provider\n\
[providers.mock]\n\
kind = \"mock\"   # no key\n\
\n\
# docs of the team\n\
[mcp.docs]\n\
url = \"https://mcp.example.com/mcp\"\n\
# the token\n\
bearer_env = \"MCPS_DOCS_TOKEN\"\n\
\n\
[web]\n\
public_url = \"https://veloce.example.org\"   # reachable here\n";

impl Fixture {
    fn new(test: &str, config: &str, project: bool) -> Self {
        let home = std::env::temp_dir().join(format!("veloce-mcps-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join("bots")).unwrap();
        std::fs::write(home.join("config.toml"), config).unwrap();
        let project = project.then(|| {
            let dir = home.join("repo/.veloce");
            std::fs::create_dir_all(dir.join("bots")).unwrap();
            dir
        });
        let mut team = Team::new(home.clone(), project.clone(), None);
        team.attachments = veloce_core::Attachments::new(home.join("cache"));
        team.open_store().unwrap();
        let (sender, notices) = broadcast::channel(64);
        let server = Server {
            hub: std::sync::Arc::new(Hub::new(team)),
            token: String::new(),
            public_url: None,
            address: None,
            notices: sender,
            push: super::push::Push::idle(),
            oauth: Default::default(),
            installs: Default::default(),
            signins: Default::default(),
            allowances: Default::default(),
            quotas: Default::default(),
            voice: crate::serve::voice::Voice::new().unwrap(),
            updates: super::updates::Updates::new(None, broadcast::channel(1).0),
        };
        let out = tokio::sync::mpsc::channel(1).0;
        let client = Client::new(std::sync::Arc::new(server), out, None);
        Self {
            client,
            home,
            project,
            notices,
        }
    }

    async fn ask(&mut self, method: &str, params: Value) -> Result<Value, String> {
        match super::mcp::call(&mut self.client, method, Params(&params)).await {
            Ok(reply) => Ok(reply.result),
            Err(e) => Err(e.message),
        }
    }

    fn file(&self) -> String {
        std::fs::read_to_string(self.home.join("config.toml")).unwrap()
    }

    fn put_bot(&self, project: bool, name: &str, mcp: &[&str]) -> PathBuf {
        let dir = if project {
            self.project.clone().unwrap()
        } else {
            self.home.clone()
        };
        let path = dir.join("bots").join(format!("{name}.toml"));
        let text = format!(
            "# bot {name}\nname = \"{name}\"\nprovider = \"mock\"\nmodel = \"m\"\n\
             mcp = {}   # servers\ntools = [\"read\"]\n",
            json!(mcp)
        );
        std::fs::write(&path, text).unwrap();
        path
    }

    fn config(&self) -> Config {
        self.client.server.hub.team().config().unwrap()
    }

    fn env_file(&self) -> String {
        std::fs::read_to_string(self.home.join("env")).unwrap_or_default()
    }
}

fn stdio(command: &str) -> Value {
    json!({"command": command, "args": ["-x"], "env": {"LOG": "warn"}, "env_from": ["MCPS_PATH_VAR"]})
}

// ---- writing -------------------------------------------------------------

#[tokio::test]
async fn a_new_server_is_added_and_the_rest_of_the_file_is_untouched() {
    let mut f = Fixture::new("create", CONFIG, false);
    let before = f.file();
    let saved = f
        .ask(
            "mcp.save",
            json!({"name": "files", "config": stdio("/bin/true"),
                   "secrets": {"MCPS_PATH_VAR": "value-of-the-secret-1"}}),
        )
        .await
        .unwrap();
    assert_eq!(saved["name"], "files");
    assert!(saved["revision"].as_str().is_some_and(|r| r.len() == 16));
    let after = f.file();
    // What was there is still there, byte for byte, in its order.
    // The new table lands after the other `[mcp.*]`: every old line is still
    // there, in the same order, and the only new ones are its own.
    let mut rest = after.lines();
    for line in before.lines() {
        assert!(
            rest.any(|l| l == line),
            "{line:?} lost or moved in:\n{after}"
        );
    }
    assert!(after.lines().count() > before.lines().count());
    for kept in [
        "# my own notes",
        "# the provider",
        "kind = \"mock\"   # no key",
        "# docs of the team",
        "# the token",
        "# reachable here",
    ] {
        assert!(after.contains(kept), "{kept} lost in:\n{after}");
    }
    assert!(
        after.contains("[mcp.files]") && after.contains("command = \"/bin/true\""),
        "{after}"
    );
    let config = f.config();
    assert!(config.mcp.contains_key("files") && config.mcp.contains_key("docs"));
    assert_eq!(config.mcp["files"].env["LOG"], "warn");
    // The secret: in the env file, never in the config, never in an answer.
    assert!(!after.contains("value-of-the-secret-1"));
    assert!(!saved.to_string().contains("value-of-the-secret-1"));
    assert!(f.env_file().contains("MCPS_PATH_VAR=value-of-the-secret-1"));
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(f.home.join("env"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    // Nobody left a temporary file behind.
    let extra: Vec<_> = std::fs::read_dir(&f.home)
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().contains(".new-"))
        .collect();
    assert!(extra.is_empty(), "{extra:?}");
    let listed = f.ask("mcp.list", json!({})).await.unwrap();
    assert!(!listed.to_string().contains("value-of-the-secret-1"));
    let files = listed["servers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "files")
        .unwrap();
    assert_eq!(
        files["secrets"],
        json!([{"name": "MCPS_PATH_VAR", "set": true}])
    );
    assert_eq!(files["transport"], "stdio");
    assert_eq!(files["revision"], saved["revision"]);
}

#[tokio::test]
async fn a_changed_server_keeps_its_place_and_its_comment() {
    let mut f = Fixture::new("update", CONFIG, false);
    let got = f.ask("mcp.get", json!({"name": "docs"})).await.unwrap();
    assert_eq!(got["scope"], "global");
    assert_eq!(got["config"]["bearer_env"], "MCPS_DOCS_TOKEN");
    let mut changed = got["config"].clone();
    changed["timeout_s"] = json!(30);
    let saved = f
        .ask(
            "mcp.save",
            json!({"name": "docs", "config": changed, "revision": got["revision"]}),
        )
        .await
        .unwrap();
    assert_ne!(saved["revision"], got["revision"]);
    let after = f.file();
    assert!(after.contains("timeout_s = 30"), "{after}");
    // The comment above the header and the tables around it stay where they were.
    let docs = after.find("# docs of the team").unwrap();
    let table = after.find("[mcp.docs]").unwrap();
    let web = after.find("[web]").unwrap();
    let provider = after.find("[providers.mock]").unwrap();
    assert!(provider < docs && docs < table && table < web, "{after}");
    assert!(after.contains("# reachable here") && after.contains("# no key"));
    // The revision given back is the one `get` gives now.
    let again = f.ask("mcp.get", json!({"name": "docs"})).await.unwrap();
    assert_eq!(again["revision"], saved["revision"]);
}

#[tokio::test]
async fn a_stale_revision_or_an_existing_name_is_refused_and_the_file_not_touched() {
    let mut f = Fixture::new("stale", CONFIG, false);
    let got = f.ask("mcp.get", json!({"name": "docs"})).await.unwrap();
    // Someone edits the file by hand in the meantime.
    let edited = f.file().replace("# the token", "# the token (edited)");
    std::fs::write(f.home.join("config.toml"), &edited).unwrap();
    let config = json!({"url": "https://other.example.com/mcp"});
    let refused = f
        .ask(
            "mcp.save",
            json!({"name": "docs", "config": config, "revision": got["revision"],
                   "secrets": {}}),
        )
        .await
        .unwrap_err();
    assert!(refused.contains("changed elsewhere"), "{refused}");
    assert_eq!(f.file(), edited);

    // Without a revision it is a creation, and the name exists.
    let exists = f
        .ask("mcp.save", json!({"name": "docs", "config": config}))
        .await
        .unwrap_err();
    assert!(exists.contains("already exists"), "{exists}");
    // A revision for a server that is not there.
    let missing = f
        .ask(
            "mcp.save",
            json!({"name": "nobody", "config": config, "revision": "0123456789abcdef"}),
        )
        .await
        .unwrap_err();
    assert!(missing.contains("no MCP server"), "{missing}");
    assert_eq!(f.file(), edited);
    // The new revision works.
    let fresh = f.ask("mcp.get", json!({"name": "docs"})).await.unwrap();
    assert_ne!(fresh["revision"], got["revision"]);
    f.ask(
        "mcp.save",
        json!({"name": "docs", "config": config, "revision": fresh["revision"]}),
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn an_invalid_declaration_is_refused_and_nothing_is_written() {
    let mut f = Fixture::new("invalid", CONFIG, false);
    let before = f.file();
    let cases = [
        (
            "both",
            json!({"command": "x", "url": "https://a.example.com/mcp"}),
        ),
        ("neither", json!({})),
        ("remote-http", json!({"url": "http://mcp.example.com/mcp"})),
        (
            "credentials",
            json!({"url": "https://user:pass@mcp.example.com/mcp"}),
        ),
        ("unknown-field", json!({"command": "x", "shell": "sh"})),
        ("timeout", json!({"command": "x", "timeout_s": 0})),
        ("big-timeout", json!({"command": "x", "timeout_s": 601})),
        ("bad-glob", json!({"command": "x", "allow_tools": ["[a"]})),
        (
            "bad-variable",
            json!({"command": "x", "env_from": ["1BAD"]}),
        ),
        ("many-args", json!({"command": "x", "args": vec!["a"; 65]})),
        (
            "long-value",
            json!({"command": "x", "args": ["a".repeat(5000)]}),
        ),
        (
            "scopes-without-oauth",
            json!({"url": "https://a.example.com/mcp", "scopes": ["r"]}),
        ),
    ];
    for (label, config) in cases {
        let answer = f
            .ask("mcp.save", json!({"name": "x", "config": config}))
            .await;
        assert!(answer.is_err(), "{label}: {answer:?}");
        assert_eq!(f.file(), before, "{label}");
    }
    // Names.
    for name in ["Bad", "a__b", "has space", "", "x".repeat(25).as_str()] {
        let answer = f
            .ask(
                "mcp.save",
                json!({"name": name, "config": {"command": "x"}}),
            )
            .await;
        assert!(answer.is_err(), "{name:?}");
    }
    // Secrets: a variable the server does not name, one that is forbidden, a bad value.
    let with = |secrets: Value| json!({"name": "x", "config": {"command": "x", "env_from": ["PATH", "MCPS_OK"]}, "secrets": secrets});
    for secrets in [
        json!({"MCPS_OTHER": "v"}),
        json!({"PATH": "/evil"}),
        json!({"MCPS_OK": "two\nlines"}),
        json!({"MCPS_OK": ""}),
        json!({"MCPS_OK": 12}),
        json!(["MCPS_OK"]),
    ] {
        let answer = f.ask("mcp.save", with(secrets.clone())).await;
        assert!(answer.is_err(), "{secrets}");
        assert_eq!(f.file(), before);
        assert!(f.env_file().is_empty(), "{secrets}");
    }
    // The same declaration, valid, passes (and only then the secret is stored).
    f.ask("mcp.save", with(json!({"MCPS_OK": "good-value"})))
        .await
        .unwrap();
    assert!(f.env_file().contains("MCPS_OK=good-value"));
    // A config.toml that would not load after the write: the write is refused.
    let broken =
        format!("{CONFIG}[mcp.damaged]\ncommand = \"a\"\nurl = \"https://x.example.com\"\n");
    std::fs::write(f.home.join("config.toml"), &broken).unwrap();
    let answer = f
        .ask(
            "mcp.save",
            json!({"name": "fine", "config": {"command": "x"}}),
        )
        .await;
    assert!(answer.unwrap_err().contains("unreadable"));
    assert_eq!(f.file(), broken);
}

#[tokio::test]
async fn the_whole_state_is_announced_in_the_full_format() {
    let mut f = Fixture::new("announce", CONFIG, false);
    f.ask(
        "mcp.save",
        json!({"name": "files", "config": {"command": "/bin/true"}}),
    )
    .await
    .unwrap();
    let Ok(Notice::McpState(state)) = f.notices.try_recv() else {
        panic!("no notice")
    };
    let keys: Vec<&str> = state
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    for key in ["name", "state", "tools", "error", "oauth"] {
        assert!(keys.contains(&key), "{key} missing in {state}");
    }
    assert_eq!(state["name"], "files");
    assert_eq!(state["state"], "idle");
}

// ---- delete and enable ---------------------------------------------------

#[tokio::test]
async fn delete_takes_the_server_out_of_global_and_project_bots() {
    let mut f = Fixture::new("delete", CONFIG, true);
    std::fs::write(f.home.join("env"), "MCPS_DOCS_TOKEN=keep-me\n").unwrap();
    let both = f.put_bot(false, "global-both", &["docs"]);
    let only = f.put_bot(false, "global-other", &["docs", "files"]);
    let project = f.put_bot(true, "project-bot", &["docs"]);
    let none = f.put_bot(false, "without", &[]);
    f.ask(
        "mcp.save",
        json!({"name": "files", "config": {"command": "/bin/true"}}),
    )
    .await
    .unwrap();
    let before_none = std::fs::read_to_string(&none).unwrap();
    assert!(f.config().bots["project-bot"].mcp == ["docs"]);

    let answer = f.ask("mcp.delete", json!({"name": "docs"})).await.unwrap();
    let mut cleaned: Vec<String> = serde_json::from_value(answer["bots"].clone()).unwrap();
    cleaned.sort();
    assert_eq!(cleaned, ["global-both", "global-other", "project-bot"]);
    let config = f.config();
    assert!(!config.mcp.contains_key("docs") && config.mcp.contains_key("files"));
    assert!(config.bots["global-both"].mcp.is_empty());
    assert_eq!(config.bots["global-other"].mcp, ["files"]);
    assert!(config.bots["project-bot"].mcp.is_empty());
    // Every bot still loads (that is what a left name would break) and keeps the rest.
    for bot in ["global-both", "global-other", "project-bot", "without"] {
        config.bot(bot).unwrap();
    }
    for path in [&both, &only, &project] {
        let text = std::fs::read_to_string(path).unwrap();
        assert!(
            text.contains("# bot ") && text.contains("tools = [\"read\"]"),
            "{text}"
        );
        assert!(!text.contains("\"docs\""), "{text}");
    }
    assert_eq!(std::fs::read_to_string(&none).unwrap(), before_none);
    // The config keeps the rest, and the variable of the server stays.
    let file = f.file();
    assert!(!file.contains("[mcp.docs]") && file.contains("# my own notes"));
    assert!(file.contains("[web]") && file.contains("[mcp.files]"));
    assert!(f.env_file().contains("MCPS_DOCS_TOKEN=keep-me"));
    let again = f
        .ask("mcp.delete", json!({"name": "docs"}))
        .await
        .unwrap_err();
    assert!(again.contains("no MCP server"));
    // The windows are told it is gone.
    let mut gone = false;
    while let Ok(Notice::McpState(state)) = f.notices.try_recv() {
        gone |= state["name"] == "docs" && state["state"] == "deleted";
    }
    assert!(gone);
}

#[tokio::test]
async fn enable_changes_only_the_mcp_key_of_a_global_or_project_bot() {
    let mut f = Fixture::new("enable", CONFIG, true);
    let global = f.put_bot(false, "g", &[]);
    let project = f.put_bot(true, "p", &["docs"]);
    f.ask(
        "mcp.save",
        json!({"name": "files", "config": {"command": "/bin/true"}}),
    )
    .await
    .unwrap();
    for (file, name) in [(&global, "g"), (&project, "p")] {
        let before = std::fs::read_to_string(file).unwrap();
        let on = f
            .ask(
                "mcp.enable",
                json!({"server": "files", "bot": name, "on": true}),
            )
            .await
            .unwrap();
        assert!(
            on["mcp"].as_array().unwrap().contains(&json!("files")),
            "{on}"
        );
        let after = std::fs::read_to_string(file).unwrap();
        // Nothing else moved: same lines but the one of the key.
        let strip = |t: &str| {
            t.lines()
                .filter(|l| !l.starts_with("mcp"))
                .collect::<Vec<_>>()
                .join("\n")
        };
        assert_eq!(strip(&before), strip(&after), "{after}");
        assert!(after.contains("# servers") || name == "g", "{after}");
        // Twice is harmless.
        f.ask(
            "mcp.enable",
            json!({"server": "files", "bot": name, "on": true}),
        )
        .await
        .unwrap();
        assert_eq!(std::fs::read_to_string(file).unwrap(), after);
    }
    assert!(f.config().bots["p"].mcp.contains(&"files".to_owned()));
    let off = f
        .ask(
            "mcp.enable",
            json!({"server": "docs", "bot": "p", "on": false}),
        )
        .await
        .unwrap();
    assert_eq!(off["mcp"], json!(["files"]));
    f.ask(
        "mcp.enable",
        json!({"server": "files", "bot": "p", "on": false}),
    )
    .await
    .unwrap();
    assert!(f.config().bots["p"].mcp.is_empty());
    // A server that does not exist, a bot that does not.
    assert!(
        f.ask(
            "mcp.enable",
            json!({"server": "ghost", "bot": "g", "on": true})
        )
        .await
        .is_err()
    );
    assert!(
        f.ask(
            "mcp.enable",
            json!({"server": "files", "bot": "ghost", "on": true})
        )
        .await
        .is_err()
    );
    // The list says who uses what, project or not.
    let listed = f.ask("mcp.list", json!({})).await.unwrap();
    let files = listed["servers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "files")
        .unwrap();
    assert_eq!(files["bots"], json!([{"name": "g", "project": false}]));
}

// ---- the test connection -------------------------------------------------

fn example() -> PathBuf {
    let mut path = std::env::current_exe().unwrap();
    path.pop();
    path.pop();
    path.push("examples/mcp-test-server");
    if !path.exists() {
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
        let built = Command::new(cargo)
            .args([
                "build",
                "--offline",
                "-p",
                "veloce-mcp",
                "--example",
                "mcp-test-server",
            ])
            .status()
            .unwrap();
        assert!(built.success() && path.exists(), "no {path:?}");
    }
    path
}

struct Http {
    child: Child,
    url: String,
}

impl Http {
    fn start(token: &str) -> Self {
        let mut child = Command::new(example())
            .env_clear()
            .env("MCP_HTTP", "127.0.0.1:0")
            .env("MCP_TOKEN", token)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut line = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        let address = line
            .trim()
            .strip_prefix("listening ")
            .expect(&line)
            .to_owned();
        Self {
            child,
            url: format!("http://{address}/mcp"),
        }
    }
}

impl Drop for Http {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[tokio::test]
async fn a_stdio_server_is_tested_without_saving_anything() {
    let mut f = Fixture::new("test-stdio", CONFIG, false);
    let before = f.file();
    let program = example().display().to_string();
    let answer = f
        .ask(
            "mcp.test",
            json!({"name": "draft", "config": {"command": program}}),
        )
        .await
        .unwrap();
    assert_eq!(answer["ok"], true, "{answer}");
    let tools = answer["tools"].as_array().unwrap();
    let echo = tools
        .iter()
        .find(|t| t["name"] == "mcp__draft__echo")
        .expect("echo");
    assert_eq!(echo["original"], "echo");
    assert!(
        echo["description"]
            .as_str()
            .unwrap()
            .contains("Gives the text back")
    );
    assert!(answer["tokens"].as_u64().unwrap() > 0);
    assert!(answer["server"]["name"].is_string());
    assert!(answer["collisions"].is_array());
    // Nothing saved, nothing left running.
    assert_eq!(f.file(), before);
    assert!(f.env_file().is_empty());
    assert!(f.client.server.hub.team().mcp.pids().await.is_empty());
    assert!(!f.config().mcp.contains_key("draft"));

    // A program that does not exist: the reason, not a failure of the call.
    let broken = f
        .ask(
            "mcp.test",
            json!({"config": {"command": "/nonexistent/server"}}),
        )
        .await
        .unwrap();
    assert_eq!(broken["ok"], false);
    assert!(
        broken["error"]
            .as_str()
            .unwrap()
            .contains("/nonexistent/server")
    );
    // A declaration that is not valid is an error of the call.
    assert!(
        f.ask(
            "mcp.test",
            json!({"config": {"url": "http://remote.example.com/mcp"}})
        )
        .await
        .is_err()
    );
    assert!(f.ask("mcp.test", json!({})).await.is_err());
    assert!(f.ask("mcp.test", json!({"name": "ghost"})).await.is_err());
}

#[tokio::test]
async fn an_http_server_is_tested_with_a_secret_kept_in_memory_only() {
    let secret = "tok-mcps-very-secret-123";
    let server = Http::start(secret);
    let mut f = Fixture::new("test-http", CONFIG, false);
    let before = f.file();
    let config = json!({"url": server.url, "bearer_env": "MCPS_TEST_TOKEN"});

    // Without the value: refused, and the reason names the variable.
    let missing = f
        .ask("mcp.test", json!({"name": "web", "config": config}))
        .await
        .unwrap();
    assert_eq!(missing["ok"], false);
    assert!(
        missing["error"]
            .as_str()
            .unwrap()
            .contains("MCPS_TEST_TOKEN"),
        "{missing}"
    );

    // With a wrong one: the server says 401, the value is not repeated.
    let wrong = f
        .ask("mcp.test", json!({"name": "web", "config": config, "secrets": {"MCPS_TEST_TOKEN": "tok-wrong-value"}}))
        .await
        .unwrap();
    assert_eq!(wrong["ok"], false);
    assert!(!wrong.to_string().contains("tok-wrong-value"));

    let good = f
        .ask(
            "mcp.test",
            json!({"name": "web", "config": config, "secrets": {"MCPS_TEST_TOKEN": secret}}),
        )
        .await
        .unwrap();
    assert_eq!(good["ok"], true, "{good}");
    assert!(
        good["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["name"] == "mcp__web__echo")
    );
    assert!(!good.to_string().contains(secret));
    // In memory only: not in the file, not in the env file, not usable afterwards.
    assert_eq!(f.file(), before);
    assert!(!f.env_file().contains(secret));
    assert!(veloce_core::config::secret("MCPS_TEST_TOKEN").is_none());
}

#[tokio::test]
async fn a_saved_server_that_runs_shows_ready_in_the_list() {
    let mut f = Fixture::new("ready", CONFIG, false);
    let program = example().display().to_string();
    f.ask(
        "mcp.save",
        json!({"name": "srv", "config": {"command": program}}),
    )
    .await
    .unwrap();
    let listed = f.ask("mcp.list", json!({})).await.unwrap();
    let find = |listed: &Value| {
        listed["servers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["name"] == "srv")
            .unwrap()
            .clone()
    };
    assert_eq!(find(&listed)["state"], "idle");
    // A bot uses it: the manager starts and lists it.
    let team = f.client.server.hub.team().clone();
    let config = team.config().unwrap();
    let (spec, dir) = team.mcp_spec("srv", &config.mcp["srv"]);
    let listing = team.mcp.tools(&spec, &dir).await.unwrap();
    assert!(!listing.tools.is_empty());
    let listed = f.ask("mcp.list", json!({})).await.unwrap();
    let srv = find(&listed);
    assert_eq!(srv["state"], "ready");
    assert_eq!(srv["tools"], json!(listing.tools.len()));
    assert!(srv["tokens"].as_u64().unwrap() > 0);
    // Saving again restarts it: it is stopped until the next use.
    let got = f.ask("mcp.get", json!({"name": "srv"})).await.unwrap();
    f.ask(
        "mcp.save",
        json!({"name": "srv", "config": got["config"], "revision": got["revision"]}),
    )
    .await
    .unwrap();
    assert!(team.mcp.pids().await.is_empty());
    assert_eq!(
        find(&f.ask("mcp.list", json!({})).await.unwrap())["state"],
        "idle"
    );
    team.mcp.shutdown().await;
}

#[tokio::test]
async fn a_server_that_cannot_start_shows_failed_with_the_reason() {
    let mut f = Fixture::new("failed", CONFIG, false);
    f.ask(
        "mcp.save",
        json!({"name": "broken", "config": {"command": "/nonexistent/server"}}),
    )
    .await
    .unwrap();
    let team = f.client.server.hub.team().clone();
    let config = team.config().unwrap();
    let (spec, dir) = team.mcp_spec("broken", &config.mcp["broken"]);
    assert!(team.mcp.tools(&spec, &dir).await.is_err());
    let listed = f.ask("mcp.list", json!({})).await.unwrap();
    let broken = listed["servers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "broken")
        .unwrap();
    assert_eq!(broken["state"], "failed");
    assert!(
        broken["error"]
            .as_str()
            .unwrap()
            .contains("/nonexistent/server")
    );
}

#[tokio::test]
async fn the_manager_tells_the_windows_when_a_server_starts_and_stops() {
    let mut f = Fixture::new("watch", CONFIG, false);
    super::mcp::watch(&f.client.server);
    let program = example().display().to_string();
    f.ask(
        "mcp.save",
        json!({"name": "srv", "config": {"command": program}}),
    )
    .await
    .unwrap();
    let team = f.client.server.hub.team().clone();
    let config = team.config().unwrap();
    let (spec, dir) = team.mcp_spec("srv", &config.mcp["srv"]);
    team.mcp.tools(&spec, &dir).await.unwrap();
    async fn until(f: &mut Fixture, wanted: &str) -> Value {
        let heard = async {
            loop {
                if let Ok(Notice::McpState(state)) = f.notices.recv().await {
                    // "ready" first comes before the listing: wait for its numbers.
                    let counted = wanted != "ready" || state["tools"].as_u64() > Some(0);
                    if state["name"] == "srv" && state["state"] == wanted && counted {
                        return state;
                    }
                }
            }
        };
        tokio::time::timeout(std::time::Duration::from_secs(10), heard)
            .await
            .unwrap_or_else(|_| panic!("never heard {wanted}"))
    }
    let ready = until(&mut f, "ready").await;
    assert!(ready["tools"].as_u64().unwrap() > 0);
    assert!(ready["error"].is_null());
    team.mcp.stop("srv").await;
    until(&mut f, "idle").await;
}
