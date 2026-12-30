//! The server itself: version, usage, folders.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result};
use serde_json::{Map, Value, json};
use veloce_core::config::ProviderKind;
use veloce_core::hub::Hub;
use veloce_core::limits::{DEFAULT_STEPS, Limits, MAX_SET_STEPS, microusd};
use veloce_core::team::expand_home;
use veloce_memory::UsageFilter;
use veloce_proto::{Completion, FsEntry, FsListing, ServerInfo, SkillInfo};

use super::rpc::{Client, Outcome, Params, reply, unknown};
use super::{bots, complete, conv, devices, processes, push, updates};
use crate::usage;

/// Version of the protocol described in `docs/PROTOCOL.md`.
const PROTOCOL: u32 = 1;

/// Folders given by one `fs.list`, and entries read to find them.
const MAX_ENTRIES: usize = 1_000;
const MAX_SCANNED: usize = 20_000;

/// Implemented methods of this module, announced by `server.hello`.
pub const METHODS: &[&str] = &[
    "server.hello",
    "usage.summary",
    "spending.get",
    "spending.set",
    "fs.list",
    "fs.complete",
    "skill.list",
];

pub async fn call(client: &mut Client, method: &str, p: Params<'_>) -> Outcome {
    let hub = client.server.hub.clone();
    match method {
        "server.hello" => reply(hello(&hub, client.server.public_url.as_deref())?),
        "usage.summary" => reply(summary(&hub, p.0)?),
        "spending.get" => reply(spending(&hub)?),
        "spending.set" => reply(set_spending(&hub, p.0)?),
        "fs.list" => reply(fs_list(&hub, p.optional_text("path")?)?),
        "fs.complete" => {
            let root = complete_root(&hub, p.conversation()?)?;
            let (global, query) = (hub.team().global.clone(), p.text("query")?.to_owned());
            // Other clients are served meanwhile.
            let found = tokio::task::spawn_blocking(move || walk(&root, &global, &query)).await?;
            reply(found)
        }
        "skill.list" => reply(skill_list(
            &hub,
            p.text("bot")?,
            p.optional_number("conversation")?,
        )?),
        _ => unknown(method),
    }
}

fn hello(hub: &Hub, public_url: Option<&str>) -> Result<ServerInfo> {
    let methods = [
        METHODS,
        conv::METHODS,
        bots::METHODS,
        devices::METHODS,
        updates::METHODS,
        processes::METHODS,
        push::METHODS,
        super::cron::METHODS,
        super::mcp::METHODS,
        super::connections::METHODS,
        super::signin::METHODS,
        super::provider_check::METHODS,
        super::quotas::METHODS,
        super::voice::METHODS,
    ];
    Ok(ServerInfo {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        protocol: PROTOCOL,
        capabilities: methods.concat().into_iter().map(str::to_owned).collect(),
        // Unusable, it is said when a bot needs it: the interface still loads.
        default_folder: default_folder(hub)
            .map(|f| f.display().to_string())
            .unwrap_or_default(),
        public_address: Some(public_url.is_some_and(|url| url.starts_with("https://"))),
    })
}

fn default_folder(hub: &Hub) -> Result<PathBuf> {
    Ok(hub.team().in_folder(None)?.config()?.default_folder()?)
}

/// `fs.list`: the folders an interface may offer as a working folder.
fn fs_list(hub: &Hub, path: Option<&str>) -> Result<FsListing> {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .and_then(|home| std::fs::canonicalize(home).ok())
        .with_context(|| veloce_i18n::t!("core.config.no_home"))?;
    let global = &hub.team().global;
    let tree = Tree {
        private: std::fs::canonicalize(global).unwrap_or_else(|_| global.clone()),
        home,
    };
    match path {
        Some(path) => tree.list(&expand_home(path)),
        None => {
            let folder = default_folder(hub).ok().filter(|f| tree.shows(f));
            tree.list(folder.as_deref().unwrap_or(&tree.home))
        }
    }
}

/// `fs.complete`: paths to suggest under the folder of the conversation, or
/// the default folder. A folder that cannot be read gives nothing, as does any
/// path that is missing or refused.
#[cfg(test)]
fn fs_complete(hub: &Hub, conversation: i64, query: &str) -> Result<Vec<Completion>> {
    let root = complete_root(hub, conversation)?;
    Ok(walk(&root, &hub.team().global, query))
}

/// Where `fs.complete` looks: the folder of the conversation, else the default one.
fn complete_root(hub: &Hub, conversation: i64) -> Result<PathBuf> {
    match hub.conversation(conversation)?.folder {
        Some(folder) => Ok(PathBuf::from(folder)),
        None => default_folder(hub),
    }
}

/// The walk itself reads the disk, up to 200 ms: not on the thread of the server.
fn walk(root: &Path, global: &Path, query: &str) -> Vec<Completion> {
    complete::Walk::new(root, global).map_or_else(Vec::new, |walk| walk.complete(query))
}

/// `skill.list`: what `bot` can load. With `conversation`, the skills of its
/// project folder are there too.
fn skill_list(hub: &Hub, bot: &str, conversation: Option<i64>) -> Result<Vec<SkillInfo>> {
    let folder = match conversation {
        Some(id) => hub.conversation(id)?.folder,
        None => None,
    };
    let team = hub.team().in_folder(folder.as_deref())?;
    Ok(team
        .skills_of(bot)?
        .into_iter()
        .map(|s| SkillInfo {
            name: s.name,
            description: s.description,
            builtin: s.core,
        })
        .collect())
}

/// What may be browsed; both paths are canonical.
struct Tree {
    home: PathBuf,
    /// The Veloce directory.
    private: PathBuf,
}

impl Tree {
    /// `path` must be canonical.
    fn shows(&self, path: &Path) -> bool {
        let hidden = |c: Component| c.as_os_str().as_encoded_bytes().starts_with(b".");
        path.strip_prefix(&self.home)
            .is_ok_and(|inside| !inside.components().any(hidden))
            && !path.starts_with(&self.private)
    }

    /// The real folder behind `path`, if it may be shown: links are followed
    /// before deciding.
    fn folder(&self, path: &Path) -> Option<PathBuf> {
        let real = std::fs::canonicalize(path).ok()?;
        (self.shows(&real) && real.is_dir()).then_some(real)
    }

    fn list(&self, path: &Path) -> Result<FsListing> {
        // The same answer whether it is missing or out of reach.
        let refused = || veloce_i18n::t!("core.folder_not_found", path = path.display());
        let real = path
            .is_absolute()
            .then(|| self.folder(path))
            .flatten()
            .with_context(refused)?;
        let mut entries: Vec<FsEntry> = std::fs::read_dir(&real)
            .with_context(refused)?
            .take(MAX_SCANNED)
            .filter_map(|entry| {
                let entry = entry.ok()?;
                let name = entry.file_name().into_string().ok()?;
                let kind = entry.file_type().ok()?;
                if name.starts_with('.') || !(kind.is_dir() || kind.is_symlink()) {
                    return None;
                }
                let path = self.folder(&entry.path())?.to_str()?.to_owned();
                Some(FsEntry { name, path })
            })
            .collect();
        entries.sort_by_cached_key(|e| (e.name.to_lowercase(), e.name.clone()));
        entries.truncate(MAX_ENTRIES);
        let parent = real.parent().filter(|_| real != self.home);
        Ok(FsListing {
            parent: parent.map(|p| p.display().to_string()),
            path: real.display().to_string(),
            entries,
        })
    }
}

/// `usage.summary`: the filters of `veloce usage`, all optional. A filter of
/// the wrong type is refused rather than ignored.
fn summary(hub: &Hub, p: &Value) -> Result<Value> {
    let text = |k: &str| match &p[k] {
        Value::Null => Ok(None),
        value => value
            .as_str()
            .map(Some)
            .with_context(|| format!("`{k}`: string expected")),
    };
    let conversation = match &p["conversation"] {
        Value::Null => None,
        value => Some(value.as_i64().context("`conversation`: integer expected")?),
    };
    let since = usage::parse_period(text("since")?.unwrap_or("30d")).map_err(anyhow::Error::msg)?;
    let by = text("by")?.map(usage::parse_key).transpose();
    let filter = UsageFilter {
        since,
        bot: text("bot")?.map(str::to_owned),
        room: text("room")?.map(str::to_owned),
        conversation,
        caller: text("caller")?.map(str::to_owned),
    };
    let report = usage::report(&hub.usage()?, filter, by.map_err(anyhow::Error::msg)?)?;
    Ok(report.json())
}

/// `spending.get`: the limits, what was spent today, and who they leave out.
fn spending(hub: &Hub) -> Result<Value> {
    let global = &hub.team().global;
    let (limits, error) = match Limits::load(global) {
        Ok(limits) => (limits, None),
        Err(e) => (Limits::default(), Some(e)),
    };
    let today = hub.team().store()?.today().map_err(anyhow::Error::msg)?;
    let config = hub.team().in_folder(None)?.config()?;
    let uncovered: Vec<&String> = config
        .bots
        .values()
        .filter(|bot| {
            let provider = config.providers.get(&bot.provider);
            provider.is_some_and(|p| p.kind == ProviderKind::ClaudeCode)
        })
        .map(|bot| &bot.name)
        .collect();
    let dollars = |micro: u64| micro as f64 / 1e6;
    let rooms = limits.room_microusd.as_ref().map(|caps| {
        caps.iter()
            .map(|(room, micro)| (room.clone(), json!(dollars(*micro))))
            .collect::<Map<String, Value>>()
    });
    Ok(json!({
        "turn_usd": limits.turn_microusd.map(dollars),
        "day_usd": limits.day_microusd.map(dollars),
        "rooms_usd": rooms.map_or(Value::Null, Value::Object),
        "max_steps": limits.max_steps.unwrap_or(DEFAULT_STEPS),
        "today_usd": dollars(today.spent_microusd),
        "date": today.date,
        "timezone": today.zone,
        "uncovered": uncovered,
        "error": error,
    }))
}

/// `spending.set`: the limits, `null` for none, the ceiling of each room,
/// and the steps of a turn. A missing one is refused: it would change a
/// limit without a word.
fn set_spending(hub: &Hub, p: &Value) -> Result<Value> {
    let amount = |key: &str| {
        let value = p.get(key).with_context(|| format!("`{key}` is required"))?;
        if value.is_null() {
            return Ok(None);
        }
        let micro = value.as_f64().and_then(microusd);
        micro
            .map(Some)
            .with_context(|| format!("`{key}`: null or an amount of 0 or more expected"))
    };
    let max_steps = p
        .get("max_steps")
        .context("`max_steps` is required")?
        .as_u64()
        .and_then(|n| u32::try_from(n).ok())
        .filter(|n| (1..=MAX_SET_STEPS).contains(n))
        .with_context(|| {
            format!("`max_steps`: a whole number from 1 to {MAX_SET_STEPS} expected")
        })?;
    let rooms = p.get("rooms_usd").context("`rooms_usd` is required")?;
    let room_microusd = if rooms.is_null() {
        None
    } else {
        let object = rooms
            .as_object()
            .context("`rooms_usd`: null or an object of room -> amount expected")?;
        let mut caps = BTreeMap::new();
        for (room, value) in object {
            let micro = value
                .as_f64()
                .and_then(microusd)
                .with_context(|| format!("`rooms_usd.{room}`: an amount of 0 or more expected"))?;
            if room.is_empty() {
                return Err(anyhow::anyhow!(
                    "`rooms_usd`: an empty room name is refused"
                ));
            }
            caps.insert(room.clone(), micro);
        }
        (!caps.is_empty()).then_some(caps)
    };
    let limits = Limits {
        max_steps: Some(max_steps),
        turn_microusd: amount("turn_usd")?,
        day_microusd: amount("day_usd")?,
        room_microusd,
    };
    limits.save(&hub.team().global)?;
    spending(hub)
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    #[test]
    fn refuses_what_is_not_a_limit() {
        let home = std::env::temp_dir().join(format!("veloce-spending-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let mut team = veloce_core::Team::new(home.clone(), None, None);
        team.open_store().unwrap();
        let hub = Hub::new(team);
        assert_eq!(spending(&hub).unwrap()["max_steps"], 200);
        assert_eq!(spending(&hub).unwrap()["rooms_usd"], Value::Null);
        let set = json!({"turn_usd": 0.5, "day_usd": null, "max_steps": 300, "rooms_usd": null});
        assert_eq!(set_spending(&hub, &set).unwrap()["turn_usd"], 0.5);
        let steps = |n: Value| json!({"turn_usd": null, "day_usd": null, "max_steps": n, "rooms_usd": null});
        let rooms =
            |r: Value| json!({"turn_usd": null, "day_usd": null, "max_steps": 5, "rooms_usd": r});
        for refused in [
            json!({}),
            json!({"turn_usd": 1, "max_steps": 5}),
            json!({"turn_usd": null, "day_usd": null}),
            json!({"turn_usd": null, "day_usd": null, "max_steps": 5}),
            json!({"turn_usd": -1, "day_usd": null, "max_steps": 5, "rooms_usd": null}),
            json!({"turn_usd": null, "day_usd": "2", "max_steps": 5, "rooms_usd": null}),
            json!({"turn_usd": null, "day_usd": 1e300, "max_steps": 5, "rooms_usd": null}),
            steps(json!(0)),
            steps(json!(1001)),
            steps(json!(2.5)),
            steps(json!(null)),
            steps(json!("5")),
            rooms(json!(5)),
            rooms(json!({"r": -1})),
            rooms(json!({"r": "2"})),
            rooms(json!({"": 1})),
        ] {
            assert!(set_spending(&hub, &refused).is_err(), "{refused}");
        }
        // Nothing was changed by what was refused.
        let now = spending(&hub).unwrap();
        assert_eq!(now["turn_usd"], 0.5);
        assert_eq!(now["day_usd"], Value::Null);
        assert_eq!(now["max_steps"], 300);
        assert_eq!(now["rooms_usd"], Value::Null);
        assert_eq!(now["error"], Value::Null);
        // A ceiling per room, in dollars; an empty object clears them.
        let set = json!({"turn_usd": 0.5, "day_usd": null, "max_steps": 300, "rooms_usd": {"kitchen": 2.5}});
        let saved = set_spending(&hub, &set).unwrap();
        assert_eq!(saved["rooms_usd"]["kitchen"], 2.5);
        let file = std::fs::read_to_string(home.join("spending.json")).unwrap();
        assert!(file.contains("room_microusd"), "{file}");
        let cleared = json!({"turn_usd": 0.5, "day_usd": null, "max_steps": 300, "rooms_usd": {}});
        assert_eq!(
            set_spending(&hub, &cleared).unwrap()["rooms_usd"],
            Value::Null
        );
        std::fs::write(home.join("spending.json"), "no").unwrap();
        assert!(spending(&hub).unwrap()["error"].is_string());
        assert_eq!(spending(&hub).unwrap()["max_steps"], 200);
        std::fs::remove_dir_all(&home).unwrap();
    }

    /// A hub with bot `a` (tool `skills`) and bot `b` (without), and a project
    /// folder that has one skill and some files.
    fn project(test: &str) -> (Hub, PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!("veloce-sys-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (home, work) = (root.join("home"), root.join("work"));
        for dir in ["home/bots", "work/src", "work/.veloce/skills/deploy"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        std::fs::write(home.join("config.toml"), "[providers.m]\nkind='mock'\n").unwrap();
        for (name, tool) in [("a", "skills"), ("b", "read")] {
            let spec = format!("name='{name}'\nprovider='m'\nmodel='m'\ntools=['{tool}']\n");
            std::fs::write(home.join(format!("bots/{name}.toml")), spec).unwrap();
        }
        let skill = "---\nname: deploy\ndescription: Ship the app\n---\nSteps.";
        std::fs::write(work.join(".veloce/skills/deploy/SKILL.md"), skill).unwrap();
        std::fs::write(work.join("src/main.rs"), "").unwrap();
        std::fs::write(work.join(".env"), "SECRET=1").unwrap();
        let mut team = veloce_core::Team::new(home, None, None);
        team.attachments = veloce_core::Attachments::new(root.join("cache"));
        team.open_store().unwrap();
        let work = work.canonicalize().unwrap();
        (Hub::new(team), work, root)
    }

    #[test]
    fn completes_under_the_folder_of_the_conversation() {
        let (hub, work, root) = project("complete");
        let id = hub.create("a", work.to_str()).unwrap().id;
        let paths = |query: &str| -> Vec<String> {
            let found = fs_complete(&hub, id, query).unwrap();
            found.into_iter().map(|c| c.path).collect()
        };
        assert_eq!(paths(""), ["src/"]);
        assert_eq!(paths("src/"), ["src/main.rs"]);
        assert_eq!(paths("main"), ["src/main.rs"]);
        for refused in ["../", ".env", ".veloce/", "src/../../", "/etc/"] {
            assert!(paths(refused).is_empty(), "{refused}");
        }
        assert_eq!(paths("gone/"), paths(".veloce/"));
        assert!(fs_complete(&hub, id + 100, "").is_err());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn completion_and_skills_come_with_the_right_of_fs_list() {
        let (hub, _, root) = project("rights");
        // The right of a device is the list of methods the server announces.
        let hello = hello(&hub, None).unwrap();
        for method in ["fs.list", "fs.complete", "skill.list"] {
            assert!(hello.capabilities.iter().any(|c| c == method), "{method}");
        }
        assert!(METHODS.contains(&"fs.complete") && METHODS.contains(&"fs.list"));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn lists_the_skills_a_bot_can_load() {
        let (hub, work, root) = project("skills");
        let id = hub.create("a", work.to_str()).unwrap().id;
        let names = |bot: &str, conversation: Option<i64>| -> Vec<(String, bool)> {
            let list = skill_list(&hub, bot, conversation).unwrap();
            list.into_iter().map(|s| (s.name, s.builtin)).collect()
        };
        let builtin = |name: &str| (name.to_owned(), true);
        let core = [
            builtin("veloce-basics"),
            builtin("veloce-team"),
            builtin("veloce-memory"),
            builtin("veloce-docs"),
        ];
        let with = names("a", Some(id));
        assert_eq!(with[..4], core);
        assert_eq!(with[4..], [("deploy".to_owned(), false)]);
        let described = skill_list(&hub, "a", Some(id)).unwrap();
        assert_eq!(described[4].description, "Ship the app");
        // Outside the project, and for a bot without the `skills` tool: the built-ins.
        assert_eq!(names("a", None), core);
        assert_eq!(names("b", Some(id)), core);
        assert!(skill_list(&hub, "nobody", None).is_err());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn never_leaves_the_home_folder() {
        let root = std::env::temp_dir().join(format!("veloce-fs-list-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for dir in [
            "home/projects/app",
            "home/.secret/inner",
            "home/veloce/bots",
            "outside/x",
        ] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        let root = root.canonicalize().unwrap();
        let home = root.join("home");
        std::fs::write(home.join("file.txt"), "").unwrap();
        symlink(root.join("outside"), home.join("escape")).unwrap();
        symlink(home.join(".secret"), home.join("revealed")).unwrap();
        symlink(home.join("veloce"), home.join("private")).unwrap();
        symlink(home.join("projects/app"), home.join("shortcut")).unwrap();
        symlink(home.join("gone"), home.join("broken")).unwrap();
        let tree = Tree {
            private: home.join("veloce"),
            home: home.clone(),
        };

        let listed = tree.list(&home).unwrap();
        let names: Vec<&str> = listed.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["projects", "shortcut"]);
        assert_eq!(listed.parent, None);
        let app = home.join("projects/app").display().to_string();
        assert_eq!(listed.entries[1].path, app);

        let inside = tree.list(&home.join("projects")).unwrap();
        assert_eq!(inside.parent, Some(home.display().to_string()));

        for refused in [
            root.clone(),
            root.join("outside"),
            home.join("escape"),
            home.join("escape/x"),
            home.join("projects/../.."),
            home.join(".secret"),
            home.join("revealed/inner"),
            home.join("private/bots"),
            home.join("veloce"),
            home.join("file.txt"),
            home.join("gone"),
            PathBuf::from("projects"),
        ] {
            assert!(tree.list(&refused).is_err(), "{}", refused.display());
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn gives_a_bounded_number_of_folders() {
        let home = std::env::temp_dir().join(format!("veloce-fs-many-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        for i in 0..MAX_ENTRIES + 5 {
            std::fs::create_dir_all(home.join(format!("d{i:05}"))).unwrap();
        }
        let home = home.canonicalize().unwrap();
        let tree = Tree {
            private: home.join("veloce"),
            home: home.clone(),
        };
        assert_eq!(tree.list(&home).unwrap().entries.len(), MAX_ENTRIES);
        std::fs::remove_dir_all(&home).unwrap();
    }
}
