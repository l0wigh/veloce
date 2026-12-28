use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::mpsc;
use veloce_core::hub::Hub;
use veloce_core::team::Team;

use super::super::rpc::{Client, Params};
use super::*;

/// An empty home for one test.
pub(super) fn dir(test: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("veloce-signin-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("bots")).unwrap();
    dir
}

/// Writes a shell script that stands for `claude` or `vibe-acp`.
pub(super) fn program(dir: &Path, name: &str, script: &str) {
    let file = dir.join(name);
    std::fs::write(&file, format!("#!/bin/sh\n{script}\n")).unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// A server whose providers `cc` and `vibe` run `dir/claude` and
/// `dir/vibe-acp`, with `dir/vibe-home`. `extra` goes at the top of the config.
pub(super) fn server(dir: &Path, extra: &str) -> Arc<Server> {
    let config = format!(
        "{extra}\n[providers.cc]\nkind='claude-code'\ncommand='{d}/claude'\n\
         [providers.vibe]\nkind='mistral-vibe'\ncommand='{d}/vibe-acp'\n\
         [providers.keyed]\nkind='openai'\nbase_url='http://127.0.0.1:1/v1'\n\
         api_key_env='VELOCE_TEST_NEVER_SET_ZZ'\n",
        d = dir.display()
    );
    std::fs::write(dir.join("config.toml"), config).unwrap();
    let mut team = Team::new(dir.to_owned(), None, None);
    team.attachments = veloce_core::Attachments::new(dir.join("cache"));
    team.open_store().unwrap();
    let mut server = Server::new(Arc::new(Hub::new(team)), "t".into(), None, None).unwrap();
    // Never the real home of Vibe.
    Arc::get_mut(&mut server).unwrap().allowances = Arc::new(crate::providers::Allowances::new(
        dir.join("vibe-home"),
        Duration::from_secs(600),
    ));
    server
}

pub(super) fn client(server: &Arc<Server>) -> Client {
    Client::new(server.clone(), mpsc::channel(8).0, Some(1))
}

pub(super) async fn ask(client: &mut Client, method: &str, params: Value) -> Result<Value, String> {
    match call(client, method, Params(&params)).await {
        Ok(r) => Ok(r.result),
        Err(e) => Err(e.message),
    }
}

/// Asks `signin.get` until the phase is one of `phases`.
pub(super) async fn until(client: &mut Client, id: &Value, phases: &[&str]) -> Value {
    for _ in 0..400 {
        let seen = ask(client, "signin.get", json!({"id": id})).await.unwrap();
        if phases.contains(&seen["step"]["phase"].as_str().unwrap()) {
            return seen["step"].clone();
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("none of {phases:?} was reached");
}

#[tokio::test]
async fn only_a_subscription_signs_in_from_here() {
    let dir = dir("kinds");
    let mut c = client(&server(&dir, ""));
    for provider in ["keyed", "nobody"] {
        let params = json!({"provider": provider});
        assert!(ask(&mut c, "signin.start", params).await.is_err());
    }
}

#[tokio::test]
async fn claude_can_be_turned_off_alone() {
    let dir = dir("off");
    let mut c = client(&server(&dir, "[web]\nclaude_sign_in = false"));
    assert!(
        ask(&mut c, "signin.start", json!({"provider": "cc"}))
            .await
            .is_err()
    );
    assert!(
        ask(&mut c, "signin.start", json!({"provider": "vibe"}))
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn a_missing_program_is_told() {
    let dir = dir("missing");
    let mut c = client(&server(&dir, ""));
    let begun = ask(&mut c, "signin.start", json!({"provider": "cc"}))
        .await
        .unwrap();
    let step = until(&mut c, &begun["id"], &["failed"]).await;
    assert_eq!(step["reason"], "program_missing");
}

#[tokio::test]
async fn a_new_sign_in_ends_the_one_before() {
    let dir = dir("twice");
    program(&dir, "claude", "exec sleep 30");
    let mut c = client(&server(&dir, ""));
    let first = ask(&mut c, "signin.start", json!({"provider": "cc"}))
        .await
        .unwrap();
    let second = ask(&mut c, "signin.start", json!({"provider": "vibe"}))
        .await
        .unwrap();
    assert_ne!(first["id"], second["id"]);
    assert!(
        ask(&mut c, "signin.get", json!({"id": first["id"]}))
            .await
            .is_err()
    );
    // Giving up the first one leaves the second alone.
    ask(&mut c, "signin.cancel", json!({"id": first["id"]}))
        .await
        .unwrap();
    assert!(
        ask(&mut c, "signin.get", json!({"id": second["id"]}))
            .await
            .is_ok()
    );
    ask(&mut c, "signin.cancel", json!({"id": second["id"]}))
        .await
        .unwrap();
    assert!(
        ask(&mut c, "signin.get", json!({"id": second["id"]}))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn a_code_is_one_visible_line_and_only_when_wanted() {
    let dir = dir("code");
    let mut c = client(&server(&dir, ""));
    let begun = ask(&mut c, "signin.start", json!({"provider": "cc"}))
        .await
        .unwrap();
    for code in ["", "two\nlines", "a b", "\u{1b}[A", "good#code"] {
        let params = json!({"id": begun["id"], "code": code});
        assert!(
            ask(&mut c, "signin.code", params).await.is_err(),
            "{code:?}"
        );
    }
}
