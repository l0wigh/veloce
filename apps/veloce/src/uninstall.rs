//! `veloce uninstall`.

use std::io::IsTerminal;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use veloce_core::config;
use veloce_i18n::t;

/// Directory that `--purge` may erase: `global` resolved, provided it holds
/// veloce data and is neither `/` nor `home` nor a parent of it.
fn purgeable(global: &Path, home: Option<&Path>) -> Result<PathBuf> {
    let dir = global
        .canonicalize()
        .with_context(|| t!("app.folder.not_found", path = global.display()))?;
    let home = home.map(|h| h.canonicalize().unwrap_or_else(|_| h.to_owned()));
    ensure!(
        dir.parent().is_some() && !home.is_some_and(|h| h.starts_with(&dir)),
        t!("uninstall.too_broad", path = dir.display())
    );
    let looks_like_veloce = dir.join("veloce.db").is_file()
        || dir.join("serve.token").is_file()
        || (dir.join("config.toml").is_file() && dir.join("bots").is_dir());
    ensure!(
        looks_like_veloce,
        t!("uninstall.not_veloce", path = dir.display())
    );
    Ok(dir)
}

/// What veloce creates in its directory. `--purge` erases nothing else.
const ENTRIES: &[&str] = &[
    "bots",
    "checkpoints",
    "claude-code",
    "config.toml",
    "docs",
    "env",
    "locales",
    "locks",
    "personas",
    "policy.toml",
    "processes",
    "push.json",
    "rooms",
    "serve.token",
    "skills",
    "snapshots",
    "spending.json",
    "veloce.db",
    "veloce.db-journal",
    "veloce.db-shm",
    "veloce.db-wal",
];

/// Erases veloce's entries, then the directory if nothing else is left.
fn purge_entries(dir: &Path) -> std::io::Result<bool> {
    for name in ENTRIES {
        let path = dir.join(name);
        // A link is removed, not what it points to.
        let removed = match path.symlink_metadata() {
            Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(&path),
            Ok(_) => std::fs::remove_file(&path),
            Err(e) => Err(e),
        };
        match removed {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    if std::fs::read_dir(dir)?.next().is_some() {
        return Ok(false);
    }
    std::fs::remove_dir(dir)?;
    Ok(true)
}

pub fn run(purge: bool, yes: bool) -> Result<()> {
    let global = config::global_dir().context(t!("app.no_home"))?;
    // Every reason to refuse comes before the first change.
    let data = if purge && global.exists() {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let dir = purgeable(&global, home.as_deref())?;
        if !yes {
            ensure!(std::io::stdin().is_terminal(), t!("uninstall.needs_yes"));
            if !crate::confirm(&t!("uninstall.confirm", path = dir.display()))? {
                println!("{}", t!("uninstall.cancelled"));
                return Ok(());
            }
        }
        Some(dir)
    } else {
        None
    };
    let exe = std::env::current_exe()?;
    let installed = crate::service::state() != crate::service::State::NotInstalled;
    // Another copy of veloce keeps its service.
    if installed && !crate::service::is_ours()? {
        println!("{}", t!("uninstall.service_kept"));
    } else {
        // Data must not be erased under a `serve` that cannot be stopped.
        if installed && data.is_some() {
            crate::service::reachable()?;
        }
        crate::service::uninstall()?;
    }
    if let Some(dir) = data {
        let emptied = purge_entries(&dir)
            .with_context(|| t!("uninstall.not_purged", path = dir.display()))?;
        // The veloce directory may be a link to the one just erased.
        if emptied && global.is_symlink() {
            std::fs::remove_file(&global)?;
        }
        println!("{}", t!("uninstall.purged", path = dir.display()));
        if !emptied {
            println!("{}", t!("uninstall.others_kept", path = dir.display()));
        }
    } else if global.exists() {
        println!("{}", t!("uninstall.data_kept", path = global.display()));
    }
    crate::web::remove_shortcut(&exe);
    // Last, so that a failure above can be retried. The binary may have been
    // inside the erased directory.
    if exe.exists() {
        self_replace::self_delete()
            .with_context(|| t!("uninstall.binary_kept", path = exe.display()))?;
    }
    println!("{}", t!("uninstall.done", path = exe.display()));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn purge_keeps_foreign_files() {
        let dir = std::env::temp_dir().join(format!("veloce-entries-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("bots")).unwrap();
        std::fs::write(dir.join("config.toml"), "").unwrap();
        std::fs::write(dir.join("thesis.txt"), "mine").unwrap();
        assert!(!purge_entries(&dir).unwrap());
        assert!(!dir.join("bots").exists() && !dir.join("config.toml").exists());
        assert!(dir.join("thesis.txt").exists());
        std::fs::remove_file(dir.join("thesis.txt")).unwrap();
        assert!(purge_entries(&dir).unwrap());
        assert!(!dir.exists());
    }

    #[test]
    fn only_a_veloce_directory_is_purged() {
        let root = std::env::temp_dir().join(format!("veloce-purge-{}", std::process::id()));
        let home = root.join("home");
        let data = home.join(".veloce");
        std::fs::create_dir_all(&data).unwrap();
        let refused = |dir: &Path| purgeable(dir, Some(&home)).is_err();

        // Nothing of veloce in it yet.
        assert!(refused(&data));
        std::fs::write(data.join("config.toml"), "").unwrap();
        assert!(refused(&data));
        std::fs::create_dir(data.join("bots")).unwrap();
        assert_eq!(
            purgeable(&data, Some(&home)).unwrap(),
            data.canonicalize().unwrap()
        );
        // Even with veloce files: the home directory, its parents, `/`.
        for dir in [&home, &root] {
            std::fs::write(dir.join("veloce.db"), "").unwrap();
            assert!(refused(dir));
            assert!(refused(&dir.join(".")));
        }
        assert!(refused(Path::new("/")));
        assert!(refused(&data.join("..")));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
