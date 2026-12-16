//! Exécution des commandes, isolées par bubblewrap quand il est disponible.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::OnceLock;

use tokio::process::Command;

use crate::{Mode, is_secret};

/// Variables transmises : tout le reste, dont les clés API, est retiré.
const ENV: &[&str] = &["PATH", "HOME", "LANG", "LC_ALL", "TERM", "USER"];

pub fn available() -> bool {
    static AVAILABLE: OnceLock<bool> = OnceLock::new();
    *AVAILABLE.get_or_init(|| {
        cfg!(target_os = "linux")
            && std::process::Command::new("bwrap")
                .args([
                    "--ro-bind",
                    "/",
                    "/",
                    "--unshare-net",
                    "--unshare-pid",
                    "true",
                ])
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success())
    })
}

/// Secrets du workspace, à masquer dans le sandbox.
fn secrets(workspace: &Path) -> Vec<PathBuf> {
    walkdir::WalkDir::new(workspace)
        .into_iter()
        .filter_entry(|e| {
            !matches!(
                e.file_name().to_str(),
                Some("target" | "node_modules" | ".git")
            )
        })
        .take(20_000)
        .filter_map(Result::ok)
        .filter(|e| {
            e.path().strip_prefix(workspace).is_ok_and(is_secret) && !e.file_type().is_symlink()
        })
        .map(|e| e.into_path())
        .collect()
}

fn bwrap(workspace: &Path, private: &Path, mode: Mode) -> Command {
    let mut c = Command::new("bwrap");
    c.args(["--ro-bind", "/", "/"]);
    let home = std::env::var_os("HOME").map(PathBuf::from);
    for dir in [
        Some(Path::new("/home")),
        Some(Path::new("/root")),
        home.as_deref(),
    ]
    .into_iter()
    .flatten()
    .chain([Path::new("/tmp"), Path::new("/run"), private])
    {
        if dir.is_dir() {
            c.arg("--tmpfs").arg(dir);
        }
    }
    c.args(["--dev", "/dev", "--proc", "/proc"]);
    // Chaînes d'outils installées dans le dossier personnel, sans leurs identifiants.
    if let Some(home) = &home {
        for sub in [".cargo/bin", ".cargo/registry", ".rustup"] {
            let dir = home.join(sub);
            c.arg("--ro-bind-try").arg(&dir).arg(&dir);
        }
    }
    c.arg(if mode == Mode::ReadOnly {
        "--ro-bind"
    } else {
        "--bind"
    })
    .arg(workspace)
    .arg(workspace);
    for path in secrets(workspace) {
        if path.is_dir() {
            c.arg("--tmpfs").arg(path);
        } else {
            c.args(["--ro-bind", "/dev/null"]).arg(path);
        }
    }
    c.args(["--unshare-pid", "--die-with-parent", "--new-session"]);
    if mode != Mode::Full {
        c.arg("--unshare-net");
    }
    c.arg("--chdir").arg(workspace).args(["--", "sh", "-c"]);
    c
}

/// Commande prête à lancer. Sans sandbox, `mode` ne peut pas être appliqué : la
/// policy demande alors une validation pour chaque commande.
pub fn command(line: &str, workspace: &Path, private: &Path, mode: Mode) -> Command {
    let mut c = if available() {
        bwrap(workspace, private, mode)
    } else {
        let mut c = Command::new("sh");
        c.arg("-c").current_dir(workspace);
        c
    };
    c.arg(line).env_clear();
    for name in ENV {
        if let Some(value) = std::env::var_os(name) {
            c.env(name, value);
        }
    }
    c.stdin(Stdio::null()).kill_on_drop(true);
    #[cfg(unix)]
    c.process_group(0);
    c
}
