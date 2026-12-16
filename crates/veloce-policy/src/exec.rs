//! Command execution, without isolation; API keys are removed from the environment.

use std::path::Path;
use std::process::Stdio;

use tokio::process::Command;

/// Variables passed on: everything else, including API keys, is removed.
const ENV: &[&str] = &["PATH", "HOME", "LANG", "LC_ALL", "TERM", "USER"];

/// Command ready to launch in the workspace.
pub fn command(line: &str, workspace: &Path) -> Command {
    let mut c = Command::new("sh");
    c.arg("-c").arg(line).current_dir(workspace).env_clear();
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
