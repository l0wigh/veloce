//! A shell script stands for `vibe-acp`: never the real one.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};

use super::super::super::rpc::Client;
use super::super::tests::{ask, client, dir, program, server, until};

const PAGE: &str = "https://auth.mistral.ai/device?user_code=ABCD-EFGH";
const LATER: &str = "2099-01-01T00:00:00.925686Z";

const HELLO: &str =
    r#"{"jsonrpc":"2.0","id":1,"result":{"authMethods":[{"id":"browser-auth-delegated"}]}}"#;
const COMPLETED: &str = r#"{"jsonrpc":"2.0","id":3,"result":{"_meta":{"browser-auth-delegated":{"status":"completed"}}}}"#;
/// What the real one does once the page is validated.
const TOKENS: &str = "echo '{}' > \"$VIBE_HOME/oidc_tokens.json\"";

fn say(line: &str) -> String {
    format!("printf '%s\\n' '{line}'")
}

/// Waits for a request, keeps it in `requests`, then does `then`.
fn on_request(then: &str) -> String {
    format!("read -r line\nprintf '%s\\n' \"$line\" >> requests\n{then}")
}

fn link(url: &str, expires_at: &str) -> String {
    say(&format!(
        r#"{{"jsonrpc":"2.0","id":2,"result":{{"_meta":{{"browser-auth-delegated":{{"attemptId":"att-1","expiresAt":"{expires_at}","signInUrl":"{url}","userCode":"ABCD-EFGH","verificationUriComplete":"{url}"}}}}}}}}"#
    ))
}

/// Starts a sign-in with a program that does `steps`.
async fn begin(test: &str, steps: &[String]) -> (PathBuf, Client, Value) {
    let dir = dir(&format!("vibe-{test}"));
    // `mod.rs` asks its `--version` when it checks the sign-in.
    let script = format!("[ \"$1\" = --version ] && exit 0\n{}", steps.join("\n"));
    program(&dir, "vibe-acp", &script);
    let mut c = client(&server(&dir, ""));
    let begun = ask(&mut c, "signin.start", json!({"provider": "vibe"}))
        .await
        .unwrap();
    (dir, c, begun["id"].clone())
}

/// The whole exchange; `last` answers the second `authenticate`.
fn exchange(url: &str, expires_at: &str, last: &str) -> [String; 3] {
    [
        on_request(&say(HELLO)),
        on_request(&link(url, expires_at)),
        on_request(last),
    ]
}

async fn failed(test: &str, steps: &[String]) -> Value {
    let (_, mut c, id) = begin(test, steps).await;
    let step = until(&mut c, &id, &["done", "failed"]).await;
    assert_eq!(step["phase"], "failed", "{test}: {step}");
    step
}

fn error(message: &str) -> String {
    say(&format!(
        r#"{{"jsonrpc":"2.0","id":3,"error":{{"code":-32602,"message":"{message}"}}}}"#
    ))
}

fn requests(dir: &Path) -> Vec<Value> {
    std::fs::read_to_string(dir.join("requests"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

#[tokio::test]
async fn signs_in_through_the_link() {
    let last = format!(
        "while [ ! -e go ]; do sleep 0.02; done\n{TOKENS}\n{}",
        say(COMPLETED)
    );
    let (dir, mut c, id) = begin("ok", &exchange(PAGE, LATER, &last)).await;
    let step = until(&mut c, &id, &["waiting", "failed"]).await;
    assert_eq!(step["url"], PAGE);
    assert_eq!(step["user_code"], "ABCD-EFGH");
    assert_eq!(step["wants_code"], false);
    assert_eq!(step["expires_at"], 4_070_908_800_i64);
    let code = json!({"id": id, "code": "abc"});
    assert!(ask(&mut c, "signin.code", code).await.is_err());
    std::fs::write(dir.join("go"), "").unwrap();
    assert_eq!(
        until(&mut c, &id, &["done", "failed"]).await["phase"],
        "done"
    );

    let sent = requests(&dir);
    assert_eq!(
        sent[0]["params"]["clientCapabilities"]["_meta"]["browser-auth-delegated"],
        true
    );
    assert_eq!(
        sent[1]["params"],
        json!({"methodId": "browser-auth-delegated"})
    );
    assert_eq!(
        sent[2]["params"]["_meta"],
        json!({"action": "complete", "attemptId": "att-1"})
    );
}

#[tokio::test]
async fn noise_is_skipped_and_requests_are_refused() {
    let noise = [
        say(r#"{"jsonrpc":"2.0","method":"session/update","params":{}}"#),
        say("not json"),
        say(r#"{"jsonrpc":"2.0","id":99,"result":{}}"#),
        say(r#"{"jsonrpc":"2.0","id":"q","method":"fs/read_text_file"}"#),
        // The answer of veloce to that request.
        on_request(&say(HELLO)),
    ]
    .join("\n");
    let steps = [
        on_request(&noise),
        on_request(&link(PAGE, LATER)),
        on_request(&format!("{TOKENS}\n{}", say(COMPLETED))),
    ];
    let (dir, mut c, id) = begin("noise", &steps).await;
    assert_eq!(
        until(&mut c, &id, &["done", "failed"]).await["phase"],
        "done"
    );
    let refused = &requests(&dir)[1];
    assert_eq!(refused["id"], "q");
    assert_eq!(refused["error"]["code"], -32601);
}

#[tokio::test]
async fn a_link_expires_by_its_date_or_by_an_error() {
    let silent = exchange(PAGE, "2020-01-01T00:00:00Z", "exec sleep 30");
    assert_eq!(failed("date", &silent).await["reason"], "expired");
    let told = error("OIDC device code expired; retry sign-in");
    let told = exchange(PAGE, LATER, &told);
    assert_eq!(failed("told", &told).await["reason"], "expired");
}

#[tokio::test]
async fn errors_are_sorted_and_hold_no_secret() {
    let lost = error("Could not reach the server");
    let step = failed("network", &exchange(PAGE, LATER, &lost)).await;
    assert_eq!(step["reason"], "unreachable");

    let leaky = error(&format!("Refused {PAGE} code ABCD-EFGH\\u001b now"));
    let step = failed("leaky", &exchange(PAGE, LATER, &leaky)).await;
    assert_eq!(step["reason"], "broken");
    assert_eq!(step["detail"], "Refused code now");
}

#[tokio::test]
async fn an_old_vibe_is_broken() {
    let old = say(r#"{"jsonrpc":"2.0","id":1,"result":{"authMethods":[]}}"#);
    let step = failed("old", &[on_request(&old)]).await;
    assert_eq!(step["reason"], "broken");
    assert!(step["detail"].as_str().unwrap().contains("too old"));
}

#[tokio::test]
async fn only_a_page_of_mistral_is_shown() {
    for (n, url) in [
        "https://mistral.ai.evil.com/x",
        "https://mistral.ai@evil.com/x",
        "https://evilmistral.ai/x",
        "https://auth.mistral.ai:8443/x",
        "http://auth.mistral.ai/x",
    ]
    .into_iter()
    .enumerate()
    {
        let steps = exchange(url, LATER, "exec sleep 30");
        let step = failed(&format!("link{n}"), &steps).await;
        assert_eq!(step["reason"], "broken", "{url}");
        let detail = step["detail"].as_str().unwrap();
        assert!(
            !detail.contains("http") && !detail.contains("ABCD"),
            "{detail}"
        );
    }
}

#[tokio::test]
async fn completed_without_tokens_is_failed() {
    let step = failed("notokens", &exchange(PAGE, LATER, &say(COMPLETED))).await;
    assert_eq!(step["reason"], "broken");
}

#[tokio::test]
async fn a_program_that_stops_or_stays_silent_is_told() {
    let step = failed("stops", &[on_request(&say(HELLO)), "exit 3".into()]).await;
    assert_eq!(step["reason"], "broken");
    let step = failed("mute", &["exec sleep 30".into()]).await;
    assert_eq!(step["reason"], "broken");
    let steps = [on_request(&say(HELLO)), "exec sleep 30".into()];
    assert_eq!(failed("nolink", &steps).await["reason"], "unreachable");
}

#[tokio::test]
async fn cancel_kills_the_program() {
    let steps = exchange(PAGE, LATER, "echo $$ > pid\nexec sleep 30");
    let (dir, mut c, id) = begin("cancel", &steps).await;
    until(&mut c, &id, &["waiting"]).await;
    let mut pid = String::new();
    for _ in 0..200 {
        pid = std::fs::read_to_string(dir.join("pid")).unwrap_or_default();
        if pid.ends_with('\n') {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let stat = PathBuf::from(format!("/proc/{}/stat", pid.trim()));
    assert!(stat.exists());
    ask(&mut c, "signin.cancel", json!({"id": id}))
        .await
        .unwrap();
    // Gone, or a zombie that waits to be reaped.
    let dead = || std::fs::read_to_string(&stat).map_or(true, |s| s.contains(") Z "));
    for _ in 0..200 {
        if dead() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the program is still running");
}
