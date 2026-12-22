#![cfg(debug_assertions)] // the installer ignores the test variables in a release build

//! `veloce install claude|vibe`, `veloce login mistral-vibe` and `veloce login`
//! (no argument), with a fake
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
        .env("VELOCE_TEST_VIBE_INSTALLER_FILE", &script)
        .env("VELOCE_TEST_VIBE_INSTALLER_SHELL", "sh")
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
    // So is the Vibe one, which needs `vibe-acp`.
    assert!(
        spaced.contains("✗ mistral-vibe (mistral-vibe) program missing"),
        "{text}"
    );
    assert!(text.contains("veloce install vibe"), "{text}");
}

#[test]
fn install_vibe_puts_both_programs_in_the_home() {
    let home = home("vibe");
    let script = "echo 'fetching vibe'\n\
        mkdir -p \"$HOME/.local/bin\"\n\
        for p in vibe vibe-acp; do\n\
        printf '#!/bin/sh\\necho \"3.2.7\"\\n' > \"$HOME/.local/bin/$p\"\n\
        chmod 755 \"$HOME/.local/bin/$p\"\ndone\n";
    std::fs::write(home.join("install.sh"), script).unwrap();
    let out = veloce(&home, &["install", "vibe"]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{text}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        text.contains("fetching vibe") && text.contains("Mistral Vibe"),
        "{text}"
    );
    assert!(text.contains("veloce login mistral-vibe"), "{text}");
    assert!(home.join(".local/bin/vibe-acp").is_file());
    // Claude was not touched.
    assert!(!home.join(".local/bin/claude").exists());
    let again = veloce(&home, &["install", "vibe"]);
    let text = String::from_utf8_lossy(&again.stdout);
    assert!(
        text.contains("already installed") && !text.contains("fetching"),
        "{text}"
    );
}

/// A `vibe` that records how it was started and signs in, and a `vibe-acp`.
fn fake_vibe_programs(home: &Path) -> PathBuf {
    let bin = home.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let vibe = format!(
        "#!/bin/sh\n{{ echo \"args=$*\"; echo \"home=$VIBE_HOME\"; echo \"flow=$VIBE_CLI_OIDC_FLOW\"; \
         echo \"key=${{MISTRAL_API_KEY:-none}}\"; echo \"mech=${{VIBE_AUTH_MECHANISM:-none}}\"; \
         echo \"config=$(test -s \"$VIBE_HOME/config.toml\" && echo yes || echo no)\"; }} > \"{}/vibe-seen\"\n\
         echo '{{}}' > \"$VIBE_HOME/oidc_tokens.json\"\n",
        home.display()
    );
    let acp = "#!/bin/sh\necho 'vibe-acp 9.9.9'\n";
    for (name, text) in [("vibe", vibe.as_str()), ("vibe-acp", acp)] {
        let file = bin.join(name);
        std::fs::write(&file, text).unwrap();
        std::fs::set_permissions(&file, std::os::unix::fs::PermissionsExt::from_mode(0o755))
            .unwrap();
    }
    bin
}

#[test]
fn login_mistral_vibe_runs_setup_in_the_home_of_veloce_and_shows_the_state() {
    let home = home("login-vibe");
    let bin = fake_vibe_programs(&home);
    let out = Command::new(env!("CARGO_BIN_EXE_veloce"))
        .args(["login", "mistral-vibe"])
        .env("HOME", &home)
        .env("VELOCE_HOME", home.join("veloce"))
        .env_remove("XDG_CONFIG_HOME")
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        // What must never reach Vibe.
        .env("MISTRAL_API_KEY", "secret-key")
        .env("VIBE_AUTH_MECHANISM", "api_key")
        .env("LANG", "C")
        .env("LC_ALL", "C")
        .current_dir(&home)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{text}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let vibe_home = home.join(".config/veloce/mistral-vibe");
    let seen = std::fs::read_to_string(home.join("vibe-seen")).unwrap();
    assert!(seen.contains("args=--setup"), "{seen}");
    assert!(
        seen.contains(&format!("home={}", vibe_home.display())),
        "{seen}"
    );
    assert!(seen.contains("flow=device"), "{seen}");
    assert!(
        seen.contains("key=none") && seen.contains("mech=none"),
        "{seen}"
    );
    // The settings of veloce were there before it started.
    assert!(seen.contains("config=yes"), "{seen}");
    let spaced = text.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        spaced.contains("mistral-vibe (mistral-vibe) connected"),
        "{text}"
    );
    assert!(!text.contains("secret-key"), "{text}");
}

#[test]
fn login_mistral_vibe_without_vibe_says_how_to_install_it() {
    let home = home("login-vibe-missing");
    let out = veloce(&home, &["login", "mistral-vibe"]);
    assert!(!out.status.success());
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(error.contains("veloce install vibe"), "{error}");
}
