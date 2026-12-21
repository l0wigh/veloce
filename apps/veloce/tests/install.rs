#![cfg(debug_assertions)] // the installer ignores the test variables in a release build

//! `veloce install claude` and `veloce login` (no argument), with a fake
//! installer and a temporary home: the real installer is never run, and the
//! real `~/.local/bin` is never touched.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn home(test: &str) -> PathBuf {
    let dir =
        PathBuf::from("/var/tmp").join(format!("veloce-cli-install-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn veloce(home: &Path, args: &[&str]) -> Output {
    let script = home.join("install.sh");
    Command::new(env!("CARGO_BIN_EXE_veloce"))
        .args(args)
        .env("HOME", home)
        .env("VELOCE_HOME", home.join("veloce"))
        .env("PATH", "/usr/bin:/bin")
        .env("VELOCE_TEST_CLAUDE_INSTALLER_FILE", &script)
        .env("VELOCE_TEST_CLAUDE_INSTALLER_SHELL", "sh")
        .env("LANG", "C")
        .env("LC_ALL", "C")
        .current_dir(home)
        .output()
        .unwrap()
}

const SCRIPT: &str = "echo 'fetching'\n\
    echo 'tries sudo' >&2\n\
    sudo true || echo \"sudo refused\"\n\
    mkdir -p \"$HOME/.local/bin\"\n\
    printf '#!/bin/sh\\necho \"3.1.4 (Claude Code)\"\\n' > \"$HOME/.local/bin/claude\"\n\
    chmod 755 \"$HOME/.local/bin/claude\"\n";

#[test]
fn install_claude_installs_once_and_force_installs_again() {
    let home = home("cli");
    std::fs::write(home.join("install.sh"), SCRIPT).unwrap();
    let out = veloce(&home, &["install", "claude"]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{text}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        text.contains("fetching") && text.contains("sudo refused"),
        "{text}"
    );
    assert!(text.contains("3.1.4 (Claude Code)"), "{text}");
    assert!(text.contains("veloce login claude"), "{text}");
    assert!(home.join(".local/bin/claude").is_file());

    let again = veloce(&home, &["install", "claude"]);
    let text = String::from_utf8_lossy(&again.stdout);
    assert!(again.status.success());
    assert!(
        text.contains("already installed") && !text.contains("fetching"),
        "{text}"
    );

    let forced = veloce(&home, &["install", "claude", "--force"]);
    let text = String::from_utf8_lossy(&forced.stdout);
    assert!(forced.status.success());
    assert!(text.contains("fetching"), "{text}");
}

#[test]
fn a_failing_installer_makes_the_command_fail() {
    let home = home("fail");
    std::fs::write(home.join("install.sh"), "echo bad >&2\nexit 4\n").unwrap();
    let out = veloce(&home, &["install", "claude"]);
    assert!(!out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("failed"),
        "{out:?}"
    );
    assert!(!home.join(".local/bin/claude").exists());
}

#[test]
fn login_alone_says_where_each_provider_stands() {
    let home = home("login");
    let config = "[providers.keyed]\nkind='openai'\nbase_url='http://127.0.0.1:1/v1'\n\
                  api_key_env='VELOCE_TEST_NEVER_SET_QQ'\n";
    let global = home.join("veloce");
    std::fs::create_dir_all(&global).unwrap();
    std::fs::write(global.join("config.toml"), config).unwrap();
    let out = veloce(&home, &["login"]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{text}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    // A pipe, not a terminal: symbols and columns, no color.
    assert!(!text.contains('\x1b'), "{text}");
    let spaced = text.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(spaced.contains("! keyed (openai) not connected"), "{text}");
    assert!(text.contains("veloce provider key keyed"), "{text}");
    // `claude` is not in this PATH: it is said, with the way to install it.
    assert!(
        spaced.contains("✗ claude-code (claude-code) program missing"),
        "{text}"
    );
    assert!(text.contains("veloce install claude"), "{text}");
}
