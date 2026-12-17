//! The server itself: version, usage, folders.

use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result};
use serde_json::Value;
use veloce_core::hub::Hub;
use veloce_core::team::expand_home;
use veloce_memory::UsageFilter;
use veloce_proto::{FsEntry, FsListing, ServerInfo};

use super::rpc::{Client, Outcome, Params, reply, unknown};
use super::{bots, conv, devices, processes, updates};
use crate::usage;

/// Version of the protocol described in `docs/PROTOCOL.md`.
const PROTOCOL: u32 = 1;

/// Folders given by one `fs.list`, and entries read to find them.
const MAX_ENTRIES: usize = 1_000;
const MAX_SCANNED: usize = 20_000;

/// Implemented methods of this module, announced by `server.hello`.
pub const METHODS: &[&str] = &["server.hello", "usage.summary", "fs.list"];

pub async fn call(client: &mut Client, method: &str, p: Params<'_>) -> Outcome {
    let hub = client.server.hub.clone();
    match method {
        "server.hello" => reply(hello(&hub)?),
        "usage.summary" => reply(summary(&hub, p.0)?),
        "fs.list" => reply(fs_list(&hub, p.optional_text("path")?)?),
        _ => unknown(method),
    }
}

fn hello(hub: &Hub) -> Result<ServerInfo> {
    let methods = [
        METHODS,
        conv::METHODS,
        bots::METHODS,
        devices::METHODS,
        updates::METHODS,
        processes::METHODS,
    ];
    Ok(ServerInfo {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        protocol: PROTOCOL,
        capabilities: methods.concat().into_iter().map(str::to_owned).collect(),
        // Unusable, it is said when a bot needs it: the interface still loads.
        default_folder: default_folder(hub)
            .map(|f| f.display().to_string())
            .unwrap_or_default(),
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
    };
    let report = usage::report(&hub.usage()?, filter, by.map_err(anyhow::Error::msg)?)?;
    Ok(report.json())
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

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
