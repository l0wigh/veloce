//! Command execution, isolated by bubblewrap when it is available.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::OnceLock;

use tokio::process::Command;

use crate::{Mode, is_secret};

/// Variables passed on: everything else, including API keys, is removed.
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

/// What isolates commands on this machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Isolation {
    Bubblewrap,
    /// Fallback that only limits writes: see [`confine`].
    Landlock,
    None,
}

pub fn detect() -> Isolation {
    if available() {
        Isolation::Bubblewrap
    } else if landlock_supported() {
        Isolation::Landlock
    } else {
        Isolation::None
    }
}

/// Creating a ruleset restricts nothing; `HardRequirement` makes it fail on a
/// kernel without landlock.
#[cfg(target_os = "linux")]
fn landlock_supported() -> bool {
    use landlock::{ABI, Access, AccessFs, CompatLevel, Compatible, Ruleset, RulesetAttr};

    Ruleset::default()
        .set_compatibility(CompatLevel::HardRequirement)
        .handle_access(AccessFs::from_all(ABI::V1))
        .and_then(|r| r.create())
        .is_ok()
}

#[cfg(not(target_os = "linux"))]
fn landlock_supported() -> bool {
    false
}

/// Secrets of the workspace, to be hidden in the sandbox.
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
    // Toolchains installed in the home directory, without their credentials.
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
    // A workspace holding the veloce directory (the home folder) must not bring
    // back its keys, token and conversations.
    if private.starts_with(workspace) && private.is_dir() {
        c.arg("--tmpfs").arg(private);
    }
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

/// Command ready to launch. Without a sandbox, `mode` cannot be applied: the
/// policy then asks for approval of each command.
pub fn command(line: &str, workspace: &Path, private: &Path, mode: Mode) -> Command {
    let mut c = if available() {
        bwrap(workspace, private, mode)
    } else {
        let mut c = Command::new("sh");
        c.arg("-c").current_dir(workspace);
        #[cfg(target_os = "linux")]
        confine(&mut c, workspace, mode);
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

/// Fallback without bubblewrap: landlock limits writes to the workspace. Neither
/// the network nor reads are restricted, hence approval is still required.
#[cfg(target_os = "linux")]
pub fn confine(command: &mut Command, workspace: &Path, mode: Mode) {
    use landlock::{
        ABI, Access, AccessFs, Ruleset, RulesetAttr, RulesetCreatedAttr, path_beneath_rules,
    };

    let abi = ABI::V3;
    let mut writable = vec![PathBuf::from("/tmp"), PathBuf::from("/dev")];
    if mode != Mode::ReadOnly {
        writable.push(workspace.to_owned());
    }
    let ruleset = Ruleset::default()
        .handle_access(AccessFs::from_all(abi))
        .and_then(|r| r.create())
        .and_then(|r| r.add_rules(path_beneath_rules(["/"], AccessFs::from_read(abi))))
        .and_then(|r| r.add_rules(path_beneath_rules(writable, AccessFs::from_all(abi))));
    let mut ruleset = ruleset.ok();
    // SAFETY: after `fork`, we only apply an already built ruleset.
    unsafe {
        command.pre_exec(move || match ruleset.take() {
            Some(rules) => rules
                .restrict_self()
                .map(drop)
                .map_err(|_| std::io::Error::from(std::io::ErrorKind::PermissionDenied)),
            None => Ok(()),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_workspace_holding_the_private_folder_does_not_expose_it() {
        if !available() {
            return;
        }
        let workspace = std::env::current_dir()
            .unwrap()
            .join(format!("../../target/sandbox-{}", std::process::id()));
        let private = workspace.join(".veloce");
        std::fs::create_dir_all(&private).unwrap();
        std::fs::write(private.join("env"), "KEY=secret").unwrap();
        let workspace = workspace.canonicalize().unwrap();
        let private = private.canonicalize().unwrap();
        let output = bwrap(&workspace, &private, Mode::ReadOnly)
            .arg("cat .veloce/env")
            .as_std_mut()
            .output()
            .unwrap();
        std::fs::remove_dir_all(&workspace).unwrap();
        assert!(!String::from_utf8_lossy(&output.stdout).contains("secret"));
        assert!(!output.status.success());
    }
}
