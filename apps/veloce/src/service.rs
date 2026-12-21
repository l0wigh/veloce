//! `veloce serve` as a systemd user service.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use anyhow::{Context, Result, bail, ensure};
use veloce_core::{Config, config};
use veloce_i18n::t;

use crate::out::{Style, Tone};

const UNIT: &str = "veloce.service";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    NotInstalled,
    Stopped,
    Running,
}

/// `$XDG_CONFIG_HOME/systemd/user`, else `~/.config/systemd/user`.
fn unit_dir() -> Result<PathBuf> {
    let absolute = |name: &str| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    let config = absolute("XDG_CONFIG_HOME")
        .or_else(|| absolute("HOME").map(|home| home.join(".config")))
        .context(t!("app.no_home"))?;
    Ok(config.join("systemd/user"))
}

fn run(args: &[&str]) -> std::io::Result<Output> {
    Command::new("systemctl").arg("--user").args(args).output()
}

fn systemctl(args: &[&str]) -> Result<()> {
    let output = run(args).map_err(|e| anyhow::anyhow!(t!("service.no_systemd", reason = e)))?;
    ensure!(
        output.status.success(),
        t!(
            "service.command_failed",
            args = args.join(" "),
            error = String::from_utf8_lossy(&output.stderr).trim()
        )
    );
    Ok(())
}

/// Fails when there is no user systemd to talk to: no systemd at all, or a
/// shell without a session bus (`su`, `sudo`, containers).
pub(crate) fn reachable() -> Result<()> {
    let reason = match run(&["show-environment"]) {
        Ok(output) if output.status.success() => return Ok(()),
        Ok(output) => String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        Err(e) => e.to_string(),
    };
    bail!(t!("service.no_systemd", reason = reason))
}

pub fn state() -> State {
    if !unit_dir().is_ok_and(|dir| dir.join(UNIT).is_file()) {
        return State::NotInstalled;
    }
    let active = run(&["is-active", UNIT]).is_ok_and(|output| {
        // Not `activating`: it is the pause of a service that keeps failing.
        matches!(
            String::from_utf8_lossy(&output.stdout).trim(),
            "active" | "reloading"
        )
    });
    if active {
        State::Running
    } else {
        State::Stopped
    }
}

/// Quoted word of a unit file. `%` starts a specifier.
fn quote(text: &str) -> Result<String> {
    ensure!(
        !text.chars().any(char::is_control),
        t!("service.bad_path", path = text.escape_debug())
    );
    let escaped = text
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('%', "%%");
    Ok(format!("\"{escaped}\""))
}

fn utf8(value: &std::ffi::OsStr) -> Result<&str> {
    value
        .to_str()
        .with_context(|| t!("service.bad_path", path = value.to_string_lossy()))
}

fn unit(exe: &Path, environment: &[(&str, OsString)]) -> Result<String> {
    let exe = utf8(exe.as_os_str())?;
    // systemd refuses these in the name of a program, however they are quoted.
    ensure!(
        !exe.contains(['"', '\'', '\\']),
        t!("service.bad_path", path = exe)
    );
    let mut lines = String::new();
    for (name, value) in environment {
        let assignment = format!("{name}={}", utf8(value)?);
        lines.push_str(&format!("Environment={}\n", quote(&assignment)?));
    }
    // `:` keeps `$` literal.
    Ok(format!(
        "# Written by `veloce service install`.\n\
         [Unit]\n\
         Description=veloce serve\n\n\
         [Service]\n\
         ExecStart=:{} serve\n\
         {lines}\
         Restart=on-failure\n\n\
         [Install]\n\
         WantedBy=default.target\n",
        quote(exe)?
    ))
}

/// What the service needs from this shell. The PATH of user services is short:
/// without it, bots would not find the programs of the user, `claude` included.
fn environment() -> Result<Vec<(&'static str, OsString)>> {
    let mut out = Vec::new();
    if let Some(dir) = std::env::var_os("VELOCE_HOME") {
        out.push(("VELOCE_HOME", std::path::absolute(dir)?.into_os_string()));
    }
    if let Some(path) = std::env::var_os("PATH") {
        let mut dirs: Vec<PathBuf> = std::env::split_paths(&path).collect();
        if let Some(home) = std::env::var_os("HOME") {
            let local = PathBuf::from(home).join(".local/bin");
            if !dirs.contains(&local) {
                dirs.push(local);
            }
        }
        out.push(("PATH", std::env::join_paths(dirs)?));
    }
    Ok(out)
}

pub fn install() -> Result<()> {
    reachable()?;
    let content = unit(&veloce_providers::this_program()?, &environment()?)?;
    let was_running = state() == State::Running;
    let dir = unit_dir()?;
    let path = dir.join(UNIT);
    std::fs::create_dir_all(&dir)
        .and_then(|()| std::fs::write(&path, content))
        .with_context(|| t!("service.not_written", path = path.display()))?;
    systemctl(&["daemon-reload"])?;
    systemctl(&["enable", "--now", UNIT])?;
    if was_running {
        systemctl(&["restart", UNIT])?;
    }
    // `enable --now` succeeds even if `serve` exits at once, e.g. port taken.
    std::thread::sleep(std::time::Duration::from_secs(1));
    let failing = run(&["show", "-p", "SubState", "--value", UNIT]).is_ok_and(|output| {
        matches!(
            String::from_utf8_lossy(&output.stdout).trim(),
            "auto-restart" | "failed"
        )
    });
    ensure!(!failing, t!("service.not_staying_up"));
    warn_missing_keys()?;
    println!("{}", t!("service.installed", path = path.display()));
    println!("{}", t!("service.logs"));
    println!("{}", t!("service.linger"));
    Ok(())
}

/// The service does not see the variables of this shell.
fn warn_missing_keys() -> Result<()> {
    let Some(global) = config::global_dir() else {
        return Ok(());
    };
    // A broken config is for `veloce doctor` to report.
    let Ok(config) = Config::load(&global, None) else {
        return Ok(());
    };
    let defined = crate::envfile::defined(&global);
    let missing: BTreeSet<&str> = config
        .bots
        .values()
        .filter_map(|bot| config.providers.get(&bot.provider)?.api_key_env.as_deref())
        .filter(|name| !defined.contains(*name))
        .collect();
    for name in missing {
        eprintln!(
            "{}",
            t!(
                "service.key_not_in_env",
                name = name,
                path = global.join("env").display()
            )
        );
    }
    Ok(())
}

/// Whether the installed service runs this binary on this veloce directory.
pub(crate) fn is_ours() -> Result<bool> {
    let text = std::fs::read_to_string(unit_dir()?.join(UNIT))?;
    let exe = veloce_providers::this_program()?;
    let ours = unit(&exe, &environment()?)?;
    let identity = |unit: &str| {
        unit.lines()
            .filter(|line| {
                line.starts_with("ExecStart=") || line.starts_with("Environment=\"VELOCE_HOME=")
            })
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    Ok(identity(&text) == identity(&ours))
}

pub fn uninstall() -> Result<()> {
    if state() == State::NotInstalled {
        println!("{}", t!("service.not_installed"));
        return Ok(());
    }
    let dir = unit_dir()?;
    let path = dir.join(UNIT);
    // Without a user systemd, removing the files is all there is to do.
    if let Err(e) = systemctl(&["disable", "--now", UNIT]) {
        if reachable().is_ok() {
            return Err(e);
        }
        eprintln!("{}", t!("service.not_stopped", error = e));
    }
    let _ = std::fs::remove_file(dir.join("default.target.wants").join(UNIT));
    std::fs::remove_file(&path)
        .with_context(|| t!("service.not_removed", path = path.display()))?;
    let _ = run(&["daemon-reload"]);
    println!("{}", t!("service.removed", path = path.display()));
    Ok(())
}

pub fn status() -> Result<()> {
    let (tone, message) = match state() {
        State::NotInstalled => (Tone::Warn, t!("service.not_installed")),
        State::Stopped => (
            Tone::Warn,
            t!("service.stopped", path = unit_dir()?.join(UNIT).display()),
        ),
        State::Running => (
            Tone::Ok,
            t!("service.running", path = unit_dir()?.join(UNIT).display()),
        ),
    };
    println!("{} {message}", Style::detect().symbol(tone));
    Ok(())
}

pub(crate) fn start() -> Result<()> {
    systemctl(&["start", UNIT])
}

/// Says nothing, for callers that print something else on stdout.
pub(crate) fn restart() -> Result<()> {
    systemctl(&["try-restart", UNIT])
}

/// The process systemd holds for the service.
pub(crate) fn main_pid() -> Option<u32> {
    let output = run(&["show", "-p", "MainPID", "--value", UNIT]).ok()?;
    String::from_utf8_lossy(&output.stdout).trim().parse().ok()
}

/// Restarts it whatever its state, after [`reset_failed`] too.
pub(crate) fn force_restart() -> Result<()> {
    systemctl(&["restart", UNIT])
}

/// A service that failed too often refuses to start until this is called.
pub(crate) fn reset_failed() {
    let _ = run(&["reset-failed", UNIT]);
}

/// Restarts the service if it is running, after an update.
pub fn restart_if_running() -> Result<()> {
    if state() == State::Running {
        systemctl(&["try-restart", UNIT])?;
        println!("{}", t!("service.restarted"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unit_quotes_paths() {
        let text = unit(
            Path::new("/opt/my tools/100%/$x/veloce"),
            &[("VELOCE_HOME", "/srv/a \"b\"\\c".into())],
        )
        .unwrap();
        assert!(text.contains("\nExecStart=:\"/opt/my tools/100%%/$x/veloce\" serve\n"));
        assert!(text.contains("\nEnvironment=\"VELOCE_HOME=/srv/a \\\"b\\\"\\\\c\"\n"));
        assert!(text.contains("\nRestart=on-failure\n"));
    }

    #[test]
    fn unit_refuses_what_systemd_cannot_run() {
        for path in ["/a\nb/veloce", "/a\"b/veloce", "/a'b/veloce"] {
            assert!(unit(Path::new(path), &[]).is_err(), "{path}");
        }
        assert!(unit(Path::new("/veloce"), &[("PATH", "/a\nb".into())]).is_err());
    }
}
