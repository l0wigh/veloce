use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::{broadcast, mpsc};
use veloce_core::hub::Hub;
use veloce_core::team::Team;

use super::super::rpc::Heard;
use super::*;
use crate::install::tests::{GOOD, GOOD_VIBE, fake_installer, fake_installer_of};
use crate::install::{Installer, Program};
use crate::providers::tests::{fake_vibe, sign_vibe_in, vibe_runs};

const ACCOUNT: &str = "someone-private@example.com";

fn dir(test: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("veloce-conn-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("bots")).unwrap();
    dir
}

/// A server whose home is `dir`, with the installer given.
fn server(dir: &Path, installer: Installer) -> Arc<Server> {
    let claude = dir.join("claude-fake");
    let script = format!(
        "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo '9.9.9'; exit 0; fi\n\
         echo '{{\"loggedIn\":true,\"email\":\"{ACCOUNT}\"}}'\n"
    );
    std::fs::write(&claude, script).unwrap();
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
    let config = format!(
        "[providers.keyed]\nkind='openai'\nbase_url='http://127.0.0.1:1/v1'\n\
         api_key_env='VELOCE_TEST_NEVER_SET_ZZ'\n\
         [providers.cc]\nkind='claude-code'\ncommand='{}'\n\
         [providers.mistral-vibe]\nkind='mistral-vibe'\ncommand='{}'\n",
        claude.display(),
        // Never the real one.
        dir.join("vibe-acp").display()
    );
    std::fs::write(dir.join("config.toml"), config).unwrap();
    let mut team = Team::new(dir.to_owned(), None, None);
    team.attachments = veloce_core::Attachments::new(dir.join("cache"));
    team.open_store().unwrap();
    let mut server = Server::new(Arc::new(Hub::new(team)), "t".into(), None, None).unwrap();
    let inner = Arc::get_mut(&mut server).unwrap();
    match installer.program {
        Program::Claude => inner.installs.claude = installer,
        Program::Vibe => inner.installs.vibe = installer,
    }
    // Never the real home of Vibe.
    inner.allowances = Arc::new(crate::providers::Allowances::new(
        dir.join("vibe-home"),
        Duration::from_secs(600),
    ));
    server
}

fn client(server: &Arc<Server>, device: Option<i64>) -> Client {
    Client::new(server.clone(), mpsc::channel(8).0, device)
}

async fn ask(client: &mut Client, method: &str, params: Value) -> Result<Value, String> {
    match call(client, method, Params(&params)).await {
        Ok(r) => Ok(r.result),
        Err(e) => Err(e.message),
    }
}

/// The notices up to the end of an installation.
async fn until_over(notices: &mut broadcast::Receiver<Notice>) -> Vec<InstallProgress> {
    let mut all = Vec::new();
    loop {
        let notice = tokio::time::timeout(Duration::from_secs(30), notices.recv())
            .await
            .expect("the installation must end")
            .unwrap();
        if let Notice::Install(progress) = notice {
            let over = !matches!(progress, InstallProgress::Line { .. });
            all.push(progress);
            if over {
                return all;
            }
        }
    }
}

async fn idle(server: &Server) {
    for _ in 0..200 {
        if !server.installs.busy.is_running() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("still running");
}

#[tokio::test]
async fn status_lists_every_provider_without_account_nor_key() {
    let dir = dir("status");
    let server = server(&dir, Installer::official(Program::Claude));
    let mut c = client(&server, None);
    let status = ask(&mut c, "providers.status", json!({})).await.unwrap();
    let sent = status.to_string();
    assert!(!sent.contains(ACCOUNT), "{sent}");
    let all: Vec<ProviderStatus> = serde_json::from_value(status).unwrap();
    let cc = all.iter().find(|p| p.name == "cc").unwrap();
    assert_eq!(cc.state, veloce_proto::ProviderState::Connected);
    assert_eq!(cc.version.as_deref(), Some("9.9.9"));
    let keyed = all.iter().find(|p| p.name == "keyed").unwrap();
    assert_eq!(keyed.state, veloce_proto::ProviderState::NotConnected);
    assert!(all.iter().any(|p| p.name == "anthropic"));
    assert!(all.iter().all(|p| p.kind != "mock"));
    assert!(all.iter().all(|p| !p.installing));
}

use veloce_proto::ProviderStatus;

#[tokio::test]
async fn install_runs_the_fake_installer_and_tells_every_connection() {
    let dir = dir("install");
    let server = server(&dir, fake_installer(&dir, GOOD));
    let mut notices = server.notices.subscribe();
    // A paired device may: Veloce has no owner device.
    let mut c = client(&server, Some(7));
    // Whatever the client adds is ignored: the source is the server's.
    let started = ask(
        &mut c,
        "providers.install",
        json!({"provider": "claude-code", "url": "https://evil.example/x.sh", "shell": "true"}),
    )
    .await
    .unwrap();
    assert_eq!(started, json!({"started": true}));
    let progress = until_over(&mut notices).await;
    let Some(InstallProgress::Done { text, .. }) = progress.last() else {
        panic!("{progress:?}");
    };
    assert!(text.contains("1.2.3"), "{text}");
    assert!(progress.iter().any(|p| matches!(p,
        InstallProgress::Line { text, provider } if text == "downloading" && provider == "claude-code")));
    assert!(dir.join(".local/bin/claude").is_file());
    idle(&server).await;
    // A connection turns it into a notification.
    let heard = c.hear(Notice::Install(progress.last().unwrap().clone()));
    let Heard::Send(line) = heard else {
        panic!("not sent");
    };
    let line: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(line["method"], "providers.install");
    assert_eq!(line["params"]["phase"], "done");
    // Installed: asked again, nothing runs and it is said.
    ask(
        &mut c,
        "providers.install",
        json!({"provider": "claude-code"}),
    )
    .await
    .unwrap();
    let again = until_over(&mut notices).await;
    let Some(InstallProgress::Done { text, .. }) = again.last() else {
        panic!("{again:?}");
    };
    assert!(text.contains("already"), "{text}");
    assert_eq!(again.len(), 1);
}

#[tokio::test]
async fn a_second_installation_is_refused_while_one_runs() {
    let dir = dir("busy");
    let script = "while [ ! -f \"$HOME/go\" ]; do sleep 0.05; done\n".to_owned() + GOOD;
    let server = server(&dir, fake_installer(&dir, &script));
    let mut notices = server.notices.subscribe();
    let mut first = client(&server, None);
    let mut other = client(&server, Some(2));
    ask(&mut first, "providers.install", json!({"provider": "cc"}))
        .await
        .unwrap();
    let status = ask(&mut other, "providers.status", json!({}))
        .await
        .unwrap();
    let status: Vec<ProviderStatus> = serde_json::from_value(status).unwrap();
    assert!(status.iter().find(|p| p.name == "cc").unwrap().installing);
    let refused = ask(&mut other, "providers.install", json!({"provider": "cc"}))
        .await
        .unwrap_err();
    assert!(refused.contains("already running"), "{refused}");
    std::fs::write(dir.join("go"), "").unwrap();
    let progress = until_over(&mut notices).await;
    assert!(matches!(
        progress.last(),
        Some(InstallProgress::Done { .. })
    ));
    // Only one script ran: its lines come once.
    let said = progress
        .iter()
        .filter(|p| matches!(p, InstallProgress::Line { text, .. } if text == "downloading"))
        .count();
    assert_eq!(said, 1);
    idle(&server).await;
}

#[tokio::test]
async fn vibe_is_installed_by_its_own_fixed_installer() {
    let dir = dir("install-vibe");
    let server = server(&dir, fake_installer_of(Program::Vibe, &dir, GOOD_VIBE));
    let mut notices = server.notices.subscribe();
    let mut c = client(&server, None);
    // The installer of Claude is not the one that runs.
    ask(
        &mut c,
        "providers.install",
        json!({"provider": "mistral-vibe"}),
    )
    .await
    .unwrap();
    let busy = ask(&mut c, "providers.status", json!({})).await.unwrap();
    let all: Vec<ProviderStatus> = serde_json::from_value(busy).unwrap();
    let only: Vec<_> = all
        .iter()
        .filter(|p| p.installing)
        .map(|p| &p.name)
        .collect();
    assert_eq!(only, ["mistral-vibe"]);
    let progress = until_over(&mut notices).await;
    let Some(InstallProgress::Done { text, provider }) = progress.last() else {
        panic!("{progress:?}");
    };
    assert_eq!(provider, "mistral-vibe");
    assert!(
        text.contains("Mistral Vibe") && text.contains("3.2.7"),
        "{text}"
    );
    assert!(dir.join(".local/bin/vibe-acp").is_file());
    assert!(dir.join(".local/bin/vibe").is_file());
    assert!(!dir.join(".local/bin/claude").exists());
    idle(&server).await;
}

#[tokio::test]
async fn the_allowance_of_vibe_comes_with_the_status_at_the_next_call() {
    let dir = dir("allowance");
    let server = server(&dir, Installer::official(Program::Claude));
    fake_vibe(
        &dir,
        "Vibe plan: 12% used, resets on 22 Jan 2027. Pay-as-you-go is on: usage past 100% is billed.",
    );
    // Not signed in: no reading, nothing started.
    let mut c = client(&server, None);
    let status = ask(&mut c, "providers.status", json!({})).await.unwrap();
    let all: Vec<ProviderStatus> = serde_json::from_value(status).unwrap();
    let vibe = all.iter().find(|p| p.name == "mistral-vibe").unwrap();
    assert_eq!(vibe.state, veloce_proto::ProviderState::NotConnected);
    assert_eq!(vibe_runs(&dir), 0);
    sign_vibe_in(&dir);
    let mut seen = None;
    for n in 0..100 {
        let status = ask(&mut c, "providers.status", json!({})).await.unwrap();
        let all: Vec<ProviderStatus> = serde_json::from_value(status.clone()).unwrap();
        let vibe = all.iter().find(|p| p.name == "mistral-vibe").unwrap();
        if n == 0 {
            // The program is not waited for.
            assert!(vibe.allowance.is_none());
            assert!(status.to_string().contains("mistral-vibe"));
        }
        if vibe.allowance.is_some() {
            seen = Some((vibe.clone(), status));
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let (vibe, sent) = seen.expect("a reading");
    let allowance = vibe.allowance.unwrap();
    assert_eq!(allowance.used_percent, 12);
    assert_eq!(allowance.resets.as_deref(), Some("22 Jan 2027"));
    assert!(allowance.pay_as_you_go);
    // On the wire: a field of the status, and absent for the others.
    let entry = sent
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "mistral-vibe")
        .unwrap();
    assert_eq!(entry["allowance"]["used_percent"], 12);
    let other = sent
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "cc")
        .unwrap();
    assert!(other.get("allowance").is_none());
    assert_eq!(vibe_runs(&dir), 1);
}

#[tokio::test]
async fn only_claude_code_providers_can_be_installed() {
    let dir = dir("refused");
    let server = server(&dir, fake_installer(&dir, GOOD));
    let mut c = client(&server, None);
    for params in [
        json!({"provider": "keyed"}),
        json!({"provider": "anthropic"}),
        json!({"provider": "nope"}),
        json!({}),
        json!({"url": "https://claude.ai/install.sh"}),
    ] {
        assert!(ask(&mut c, "providers.install", params).await.is_err());
    }
    assert!(!server.installs.busy.is_running());
    assert!(!dir.join(".local").exists());
    let unknown = ask(&mut c, "providers.nothing", json!({}))
        .await
        .unwrap_err();
    assert!(unknown.contains("unknown method"), "{unknown}");
}

#[tokio::test]
async fn a_failed_installation_is_told_and_frees_the_slot() {
    let dir = dir("failed");
    let server = server(&dir, fake_installer(&dir, "echo no >&2\nexit 9\n"));
    let mut notices = server.notices.subscribe();
    let mut c = client(&server, None);
    ask(&mut c, "providers.install", json!({"provider": "cc"}))
        .await
        .unwrap();
    let progress = until_over(&mut notices).await;
    assert!(
        matches!(progress.last(), Some(InstallProgress::Failed { text, .. }) if text.contains('9'))
    );
    idle(&server).await;
    assert!(
        ask(&mut c, "providers.install", json!({"provider": "cc"}))
            .await
            .is_ok()
    );
    let _ = until_over(&mut notices).await;
    idle(&server).await;
}

#[test]
fn the_methods_are_announced_and_no_tool_of_a_bot_leads_to_them() {
    for method in METHODS {
        assert!(super::super::system::METHODS.iter().all(|m| m != method));
    }
    // The tools of a bot run in `veloce-core`, which does not know this server:
    // none has the name of a method, and the built-in ones are all listed here.
    let names: Vec<String> = [
        "read",
        "write",
        "edit",
        "glob",
        "grep",
        "shell",
        "http_fetch",
        "web_search",
    ]
    .map(String::from)
    .into();
    let tools = veloce_tools::builtins(&names).unwrap();
    for tool in tools {
        let name = tool.def().name;
        assert!(
            !name.contains("install") && !name.starts_with("providers"),
            "{name}"
        );
    }
    assert!(veloce_tools::builtins(&["providers.install".into()]).is_err());
    assert!(veloce_tools::builtins(&["install".into()]).is_err());
}
