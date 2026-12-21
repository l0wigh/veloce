use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use veloce_core::Config;
use veloce_core::config::set_secret;
use veloce_proto::ProviderState;

use super::*;

const ACCOUNT: &str = "someone-private@example.com";
const KEY: &str = "sk-test-very-secret-key-0123456789";

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("veloce-providers-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("bots")).unwrap();
    dir
}

/// A `claude` that answers `--version` and `auth status` (which names an
/// account, as the real one does).
fn fake_claude(dir: &Path, signed_in: bool) -> PathBuf {
    let file = dir.join("claude");
    let script = format!(
        "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo '9.9.9 (Claude Code)'; exit 0; fi\n\
         echo '{{\"loggedIn\":{signed_in},\"email\":\"{ACCOUNT}\"}}'\n"
    );
    std::fs::write(&file, script).unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
    file
}

fn config(dir: &Path, claude: &str) -> Config {
    let text = format!(
        "[providers.keyed]\nkind='openai'\nbase_url='http://127.0.0.1:1/v1'\napi_key_env='VELOCE_TEST_KEYED_{id}'\n\
         [providers.open]\nkind='openai'\nbase_url='http://127.0.0.1:1/v1'\n\
         [providers.cc]\nkind='claude-code'\ncommand='{claude}'\n",
        id = std::process::id()
    );
    std::fs::write(dir.join("config.toml"), text).unwrap();
    for (bot, provider) in [("a", "cc"), ("b", "keyed"), ("c", "cc")] {
        let spec = format!("name='{bot}'\nprovider='{provider}'\nmodel='m'\n");
        std::fs::write(dir.join("bots").join(format!("{bot}.toml")), spec).unwrap();
    }
    Config::load(dir, None).unwrap()
}

fn find<'a>(all: &'a [ProviderStatus], name: &str) -> &'a ProviderStatus {
    all.iter().find(|p| p.name == name).unwrap()
}

#[tokio::test]
async fn a_signed_in_claude_is_connected_with_its_version() {
    let dir = temp("in");
    let claude = fake_claude(&dir, true);
    let config = config(&dir, claude.to_str().unwrap());
    let all = statuses(&config, &dir, false).await;
    let cc = find(&all, "cc");
    assert_eq!(cc.state, ProviderState::Connected);
    assert_eq!(cc.installed, Some(true));
    assert_eq!(cc.version.as_deref(), Some("9.9.9 (Claude Code)"));
    assert_eq!(cc.bots, ["a", "c"]);
    assert!(!cc.installing);
}

#[tokio::test]
async fn a_signed_out_claude_is_not_connected() {
    let dir = temp("out");
    let claude = fake_claude(&dir, false);
    let config = config(&dir, claude.to_str().unwrap());
    let all = statuses(&config, &dir, false).await;
    let cc = find(&all, "cc");
    assert_eq!(cc.state, ProviderState::NotConnected);
    assert_eq!(cc.installed, Some(true));
}

#[tokio::test]
async fn a_missing_claude_is_a_missing_program() {
    let dir = temp("missing");
    let absent = dir.join("nowhere").join("claude");
    let config = config(&dir, absent.to_str().unwrap());
    let all = statuses(&config, &dir, true).await;
    let cc = find(&all, "cc");
    assert_eq!(cc.state, ProviderState::ProgramMissing);
    assert_eq!(cc.installed, Some(false));
    assert_eq!(cc.version, None);
    // An installation is said to be running for `claude-code` only.
    assert!(cc.installing);
    assert!(!find(&all, "keyed").installing);
}

#[tokio::test]
async fn a_key_is_present_or_not_and_never_shown() {
    let dir = temp("key");
    let claude = fake_claude(&dir, true);
    let config = config(&dir, claude.to_str().unwrap());
    let var = format!("VELOCE_TEST_KEYED_{}", std::process::id());
    let before = statuses(&config, &dir, false).await;
    assert_eq!(find(&before, "keyed").state, ProviderState::NotConnected);
    assert_eq!(
        find(&before, "keyed").key_env.as_deref(),
        Some(var.as_str())
    );
    assert_eq!(find(&before, "keyed").bots, ["b"]);
    set_secret(&var, KEY);
    let after = statuses(&config, &dir, false).await;
    assert_eq!(find(&after, "keyed").state, ProviderState::Connected);
    assert_eq!(find(&after, "keyed").installed, None);
    // No key needed: connected, and no bot.
    assert_eq!(find(&after, "open").state, ProviderState::Connected);
    assert!(find(&after, "open").bots.is_empty());
    // Nothing of the key nor of the account leaves.
    let sent = serde_json::to_string(&after).unwrap();
    assert!(!sent.contains(KEY) && !sent.contains(ACCOUNT), "{sent}");
    let sent = serde_json::to_string(&before).unwrap();
    assert!(!sent.contains(KEY) && !sent.contains(ACCOUNT), "{sent}");
}
