use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use std::time::Duration;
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

/// A `vibe-acp` that answers `--version`, and `/usage` as Vibe does, in the
/// three lines of ACP it is given. It counts its starts in `vibe-runs`.
pub(crate) fn fake_vibe(dir: &Path, usage: &str) -> PathBuf {
    let file = dir.join("vibe-acp");
    let script = format!(
        "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo 'vibe-acp 9.9.9'; exit 0; fi\n\
         echo run >> \"{dir}/vibe-runs\"\nn=0\n\
         while read line; do\n n=$((n+1))\n case $n in\n\
         1) echo '{{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{{\"protocolVersion\":1}}}}';;\n\
         2) echo '{{\"jsonrpc\":\"2.0\",\"id\":2,\"result\":{{\"sessionId\":\"s\"}}}}';;\n\
         3) echo '{{\"jsonrpc\":\"2.0\",\"method\":\"session/update\",\"params\":{{\"update\":{{\"sessionUpdate\":\"agent_message_chunk\",\"content\":{{\"type\":\"text\",\"text\":\"{usage}\"}}}}}}}}'\n\
            echo '{{\"jsonrpc\":\"2.0\",\"id\":3,\"result\":{{\"stopReason\":\"end_turn\"}}}}';;\n\
         esac\n done\n",
        dir = dir.display()
    );
    std::fs::write(&file, script).unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
    file
}

/// How many times the fake `vibe-acp` was started for a reading.
pub(crate) fn vibe_runs(dir: &Path) -> usize {
    std::fs::read_to_string(dir.join("vibe-runs")).map_or(0, |t| t.lines().count())
}

/// Signs the fake Vibe in: a token file that is not empty.
pub(crate) fn sign_vibe_in(dir: &Path) -> PathBuf {
    let home = dir.join("vibe-home");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(home.join("oidc_tokens.json"), "{\"secret\":\"tok-0123\"}").unwrap();
    home
}

fn config(dir: &Path, claude: &str) -> Config {
    // Never the real `vibe-acp`.
    config_with_vibe(dir, claude, dir.join("nowhere/vibe-acp").to_str().unwrap())
}

pub(crate) fn config_with_vibe(dir: &Path, claude: &str, vibe: &str) -> Config {
    let text = format!(
        "[providers.keyed]\nkind='openai'\nbase_url='http://127.0.0.1:1/v1'\napi_key_env='VELOCE_TEST_KEYED_{id}'\n\
         [providers.open]\nkind='openai'\nbase_url='http://127.0.0.1:1/v1'\n\
         [providers.cc]\nkind='claude-code'\ncommand='{claude}'\n\
         [providers.mistral-vibe]\nkind='mistral-vibe'\ncommand='{vibe}'\n",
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
    let all = statuses_with(&config, &dir, None, &dir.join("vibe-home"), None).await;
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
    let all = statuses_with(&config, &dir, None, &dir.join("vibe-home"), None).await;
    let cc = find(&all, "cc");
    assert_eq!(cc.state, ProviderState::NotConnected);
    assert_eq!(cc.installed, Some(true));
}

#[tokio::test]
async fn a_missing_claude_is_a_missing_program() {
    let dir = temp("missing");
    let absent = dir.join("nowhere").join("claude");
    let config = config(&dir, absent.to_str().unwrap());
    let all = statuses_with(
        &config,
        &dir,
        Some(Program::Claude),
        &dir.join("vibe-home"),
        None,
    )
    .await;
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
    let before = statuses_with(&config, &dir, None, &dir.join("vibe-home"), None).await;
    assert_eq!(find(&before, "keyed").state, ProviderState::NotConnected);
    assert_eq!(
        find(&before, "keyed").key_env.as_deref(),
        Some(var.as_str())
    );
    assert_eq!(find(&before, "keyed").bots, ["b"]);
    set_secret(&var, KEY);
    let after = statuses_with(&config, &dir, None, &dir.join("vibe-home"), None).await;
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

fn vibe_status(all: &[ProviderStatus]) -> &ProviderStatus {
    find(all, "mistral-vibe")
}

async fn read_with(config: &Config, dir: &Path, cache: &Arc<Allowances>) -> Vec<ProviderStatus> {
    statuses_with(config, dir, None, &dir.join("vibe-home"), Some(cache)).await
}

#[tokio::test]
async fn vibe_is_missing_signed_out_or_connected_by_its_files() {
    let dir = temp("vibe-states");
    let absent = config(&dir, "claude-nowhere");
    let all = statuses_with(&absent, &dir, None, &dir.join("vibe-home"), None).await;
    assert_eq!(vibe_status(&all).state, ProviderState::ProgramMissing);
    assert_eq!(vibe_status(&all).installed, Some(false));

    let vibe = fake_vibe(&dir, "unused");
    let config = config_with_vibe(&dir, "claude-nowhere", vibe.to_str().unwrap());
    // No home, then an empty token file: not connected.
    let home = dir.join("vibe-home");
    let all = statuses_with(&config, &dir, None, &home, None).await;
    assert_eq!(vibe_status(&all).state, ProviderState::NotConnected);
    assert_eq!(vibe_status(&all).version.as_deref(), Some("vibe-acp 9.9.9"));
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(home.join("oidc_tokens.json"), "").unwrap();
    let all = statuses_with(&config, &dir, None, &home, None).await;
    assert_eq!(vibe_status(&all).state, ProviderState::NotConnected);
    sign_vibe_in(&dir);
    let all = statuses_with(&config, &dir, Some(Program::Vibe), &home, None).await;
    let vibe = vibe_status(&all);
    assert_eq!(vibe.state, ProviderState::Connected);
    assert_eq!(vibe.installed, Some(true));
    assert_eq!(vibe.allowance, None);
    // The installation of Vibe is said for Vibe only.
    assert!(vibe.installing);
    assert!(!find(&all, "cc").installing);
    // Nothing of the token leaves, and nothing was started to say it.
    assert!(!serde_json::to_string(&all).unwrap().contains("tok-0123"));
    assert_eq!(vibe_runs(&dir), 0);
}

/// Waits for a reading to be there.
async fn until_read(config: &Config, dir: &Path, cache: &Arc<Allowances>) -> ProviderStatus {
    for _ in 0..100 {
        let all = read_with(config, dir, cache).await;
        if vibe_status(&all).allowance.is_some() {
            return vibe_status(&all).clone();
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("no reading");
}

#[tokio::test]
async fn the_allowance_comes_in_the_background_and_is_kept_ten_minutes() {
    let dir = temp("vibe-allowance");
    let home = sign_vibe_in(&dir);
    let usage = "Vibe plan: 12% used, resets on 22 Jan 2027.";
    let vibe = fake_vibe(&dir, usage);
    let config = config_with_vibe(&dir, "claude-nowhere", vibe.to_str().unwrap());
    let cache = Arc::new(Allowances::new(home, Duration::from_secs(600)));
    // Not waiting for the program: nothing the first time.
    let first = read_with(&config, &dir, &cache).await;
    assert_eq!(vibe_status(&first).state, ProviderState::Connected);
    assert_eq!(vibe_status(&first).allowance, None);
    let got = until_read(&config, &dir, &cache).await;
    assert_eq!(
        got.allowance,
        Some(Allowance {
            used_percent: 12,
            resets: Some("22 Jan 2027".into()),
            pay_as_you_go: false
        })
    );
    // Asked again and again: the same value, from a single program.
    for _ in 0..3 {
        let all = read_with(&config, &dir, &cache).await;
        assert_eq!(vibe_status(&all).allowance, got.allowance);
    }
    assert_eq!(vibe_runs(&dir), 1);
    // Only Vibe has one.
    let all = read_with(&config, &dir, &cache).await;
    assert!(
        all.iter()
            .filter(|p| p.kind != "mistral-vibe")
            .all(|p| p.allowance.is_none())
    );
}

#[tokio::test]
async fn an_old_reading_is_made_again_and_a_signed_out_vibe_is_never_read() {
    let dir = temp("vibe-again");
    let home = sign_vibe_in(&dir);
    let vibe = fake_vibe(
        &dir,
        "Vibe plan: 100% used, resets on 3 Feb 2027. Vibe Code is paused until it resets.",
    );
    let config = config_with_vibe(&dir, "claude-nowhere", vibe.to_str().unwrap());
    // Every reading is old at once.
    let cache = Arc::new(Allowances::new(home.clone(), Duration::ZERO));
    let got = until_read(&config, &dir, &cache).await;
    assert_eq!(got.allowance.unwrap().used_percent, 100);
    for _ in 0..100 {
        let _ = read_with(&config, &dir, &cache).await;
        if vibe_runs(&dir) >= 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(vibe_runs(&dir) >= 2);

    // Signed out: nothing is started.
    let out = temp("vibe-out");
    let vibe = fake_vibe(&out, "Vibe plan: 1% used.");
    let config = config_with_vibe(&out, "claude-nowhere", vibe.to_str().unwrap());
    let cache = Arc::new(Allowances::new(out.join("vibe-home"), Duration::ZERO));
    for _ in 0..3 {
        let all = read_with(&config, &out, &cache).await;
        assert_eq!(vibe_status(&all).state, ProviderState::NotConnected);
        assert_eq!(vibe_status(&all).allowance, None);
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    assert_eq!(vibe_runs(&out), 0);
}

#[tokio::test]
async fn a_failure_does_not_offer_an_old_reading_as_new() {
    let dir = temp("vibe-stale");
    let home = sign_vibe_in(&dir);
    let vibe = fake_vibe(&dir, "Vibe plan: 12% used, resets on 22 Jan 2099.");
    let config = config_with_vibe(&dir, "claude-nowhere", vibe.to_str().unwrap());
    let cache = Arc::new(Allowances::new(home, Duration::ZERO));
    let provider = config.providers.get("mistral-vibe").unwrap();

    // A successful reading that the quotas have not taken yet.
    let (before, running) = cache.read("mistral-vibe", cache.reader(provider, &dir));
    assert_eq!(before, None);
    if let Some(mut running) = running {
        let _ = running.changed().await;
    }
    assert_eq!(
        cache
            .slots()
            .get("mistral-vibe")
            .unwrap()
            .value
            .as_ref()
            .unwrap()
            .used_percent,
        12
    );

    // The next attempt fails: the old reading is not a new one for quotas.
    std::fs::remove_file(&vibe).unwrap();
    assert_eq!(cache.take("mistral-vibe", provider, &dir).await, None);
    std::fs::remove_dir_all(&dir).unwrap();
}
