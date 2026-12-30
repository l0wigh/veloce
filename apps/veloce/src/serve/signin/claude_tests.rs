use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::{mpsc, watch};
use veloce_proto::{SignInFailure, SignInStep};

use super::super::tests::{ask, client, dir, program, server, until};
use super::super::{Attempt, Client};
use super::*;

const LINK: &str = "https://claude.ai/oauth/authorize?code=true&state=st4te-secret";

/// A fake `claude` whose `auth login` runs `login`, with `$d` its folder. It
/// is signed in once `$d/in` exists.
fn claude(dir: &Path, login: &str) {
    let script = format!(
        r#"d='{d}'
case "$*" in
--version) echo '1.0.0' ;;
'auth status')
    if [ -f "$d/in" ]; then echo '{{"loggedIn":true}}'; else echo '{{"loggedIn":false}}'; exit 1; fi ;;
'auth login')
    [ "$BROWSER" = /bin/false ] || exit 9
{login}
    ;;
*) exit 8 ;;
esac"#,
        d = dir.display()
    );
    program(dir, "claude", &script);
}

/// Prints what the real program prints, the prompt without a line end.
fn prompt(link: &str) -> String {
    format!(
        "echo 'Opening browser to sign in…'\n\
         echo \"If the browser didn't open, visit:\"\n\
         echo '{link}'\n\
         printf 'Paste code here if prompted > '"
    )
}

async fn start(client: &mut Client) -> Value {
    let begun = ask(client, "signin.start", json!({"provider": "cc"}))
        .await
        .unwrap();
    begun["id"].clone()
}

async fn send(client: &mut Client, id: &Value, code: &str) {
    let params = json!({"id": id, "code": code});
    ask(client, "signin.code", params).await.unwrap();
}

/// Runs the driver alone, with short waits.
async fn alone(dir: &Path, waits: Waits, code: Option<&str>) -> Result<(), Stopped> {
    let step = Arc::new(watch::Sender::new(SignInStep::Starting));
    let (codes, given) = mpsc::channel(1);
    if let Some(code) = code {
        codes.try_send(code.to_owned()).unwrap();
    }
    let mut attempt = Attempt {
        program: dir.join("claude"),
        vibe_home: dir.join("vibe-home"),
        workdir: dir.to_owned(),
        step,
        codes: given,
    };
    drive(&mut attempt, waits).await
}

const SHORT: Waits = Waits {
    link: Duration::from_millis(400),
    end: Duration::from_millis(400),
};

#[tokio::test]
async fn a_code_signs_in() {
    let dir = dir("claude-code");
    let login = format!(
        "{}\nread code\n[ \"$code\" = 'good#code' ] || exit 1\n: > \"$d/in\"",
        prompt(LINK)
    );
    claude(&dir, &login);
    let mut c = client(&server(&dir, ""));
    let id = start(&mut c).await;
    let step = until(&mut c, &id, &["waiting", "failed"]).await;
    assert_eq!(step["url"], LINK);
    assert_eq!(step["wants_code"], true);
    send(&mut c, &id, "good#code").await;
    let step = until(&mut c, &id, &["done", "failed"]).await;
    assert_eq!(step["phase"], "done", "{step}");
}

#[tokio::test]
async fn the_browser_may_sign_in_without_a_code() {
    let dir = dir("claude-browser");
    let login = format!("{}\nsleep 0.3\n: > \"$d/in\"", prompt(LINK));
    claude(&dir, &login);
    let mut c = client(&server(&dir, ""));
    let id = start(&mut c).await;
    let step = until(&mut c, &id, &["done", "failed"]).await;
    assert_eq!(step["phase"], "done", "{step}");
}

#[tokio::test]
async fn a_refused_code_leaves_room_for_another_try() {
    let dir = dir("claude-refused");
    // Repeats the code, its halves and the link, to check they are masked.
    let login = format!(
        "{}\nread code\n\
         if [ \"$code\" = 'good#code' ]; then : > \"$d/in\"; exit 0; fi\n\
         printf '\\033[31mCouldn'\\''t log in: That code wasn'\\''t accepted (%s, %s, st4te-secret) {LINK}\\033[0m\\n' \"$code\" \"${{code%#*}}\" >&2\n\
         exit 1",
        prompt(LINK)
    );
    claude(&dir, &login);
    let mut c = client(&server(&dir, ""));
    let id = start(&mut c).await;
    until(&mut c, &id, &["waiting"]).await;
    send(&mut c, &id, "wrongcode#otherhalf").await;
    let step = until(&mut c, &id, &["done", "failed"]).await;
    assert_eq!(step["reason"], "code_refused", "{step}");
    assert_eq!(
        step["detail"],
        "Couldn't log in: That code wasn't accepted (…, …, …) …"
    );

    let id = start(&mut c).await;
    until(&mut c, &id, &["waiting"]).await;
    send(&mut c, &id, "good#code").await;
    let step = until(&mut c, &id, &["done", "failed"]).await;
    assert_eq!(step["phase"], "done", "{step}");
}

#[tokio::test]
async fn a_misleading_link_is_not_shown() {
    for (n, link) in [
        "https://claude.ai.evil.com/x",
        "https://claude.ai@evil.com/x",
        "https://user@claude.ai/x",
        "https://claude.ai:8443/x",
        "https://evilclaude.ai/x",
        "http://claude.ai/x",
    ]
    .iter()
    .enumerate()
    {
        let dir = dir(&format!("claude-evil-{n}"));
        claude(&dir, &format!("{}\nexec sleep 30", prompt(link)));
        let stopped = alone(&dir, WAITS, None).await.unwrap_err();
        assert_eq!(stopped, Stopped::new(SignInFailure::Broken, None), "{link}");
    }
    for link in ["https://claude.com/x", "https://console.anthropic.com/x"] {
        assert_eq!(allowed(link).as_deref(), Some(link));
    }
}

#[tokio::test]
async fn a_link_in_pieces_is_read_whole() {
    let dir = dir("claude-pieces");
    let login = "printf 'visit:\\n\\033]8;;x\\007https://claude.ai/oauth/auth'\n\
                 sleep 0.4\n\
                 printf 'orize?a=1\\033]8;;\\007\\nPaste code here > '\n\
                 exec sleep 30";
    claude(&dir, login);
    let mut c = client(&server(&dir, ""));
    let id = start(&mut c).await;
    let step = until(&mut c, &id, &["waiting", "failed"]).await;
    assert_eq!(step["url"], "https://claude.ai/oauth/authorize?a=1");
}

#[tokio::test]
async fn no_link_in_time_is_unreachable() {
    let dir = dir("claude-silent");
    claude(&dir, "echo 'Opening browser to sign in…'\nexec sleep 30");
    let stopped = alone(&dir, SHORT, None).await.unwrap_err();
    assert_eq!(stopped.reason, SignInFailure::Unreachable);
}

#[tokio::test]
async fn an_error_without_a_link_is_told() {
    let dir = dir("claude-offline");
    claude(&dir, "echo 'Error: getaddrinfo ENOTFOUND' >&2\nexit 1");
    let stopped = alone(&dir, WAITS, None).await.unwrap_err();
    assert_eq!(stopped.reason, SignInFailure::Unreachable);
    assert_eq!(stopped.detail.unwrap(), "Error: getaddrinfo ENOTFOUND");

    claude(
        &dir,
        "head -c 300000 /dev/zero | tr '\\0' x\necho\necho oops\nexit 1",
    );
    let stopped = alone(&dir, WAITS, None).await.unwrap_err();
    assert_eq!(
        stopped,
        Stopped::new(SignInFailure::Broken, Some("oops".into()))
    );
}

#[tokio::test]
async fn a_program_stuck_after_the_code_is_broken() {
    let dir = dir("claude-stuck");
    let login = format!(
        "{}\nread code\necho \"got $code\"\nexec sleep 30",
        prompt(LINK)
    );
    claude(&dir, &login);
    let stopped = alone(&dir, SHORT, Some("stuck-code")).await.unwrap_err();
    assert_eq!(
        stopped,
        Stopped::new(SignInFailure::Broken, Some("got …".into()))
    );
}

#[tokio::test]
async fn a_prompt_that_comes_after_the_code_is_left_out() {
    let dir = dir("claude-late-prompt");
    let login = format!(
        "echo '{LINK}'\nsleep 0.1\nprintf 'Paste code here if prompted > '\n\
         read code\necho 'Error: invalid configuration'\nexit 1"
    );
    claude(&dir, &login);
    let stopped = alone(&dir, WAITS, Some("late-code")).await.unwrap_err();
    // Not `CodeRefused`: only the prompt speaks of a code.
    assert_eq!(
        stopped,
        Stopped::new(
            SignInFailure::Broken,
            Some("Error: invalid configuration".into())
        )
    );
}

#[tokio::test]
async fn success_without_being_signed_in_fails() {
    let dir = dir("claude-liar");
    claude(&dir, &format!("{}\nexit 0", prompt(LINK)));
    let mut c = client(&server(&dir, ""));
    let id = start(&mut c).await;
    let step = until(&mut c, &id, &["done", "failed"]).await;
    assert_eq!(step["reason"], "broken", "{step}");
}

/// Gone, or dead and not yet reaped.
fn dead(pid: &str) -> bool {
    std::fs::read_to_string(format!("/proc/{}/stat", pid.trim()))
        .map_or(true, |stat| stat.contains(") Z "))
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn cancel_kills_the_program_and_what_it_started() {
    let dir = dir("claude-cancel");
    let login = format!(
        "sleep 30 &\necho \"$$ $!\" > \"$d/pids\"\n{}\nwait",
        prompt(LINK)
    );
    claude(&dir, &login);
    let mut c = client(&server(&dir, ""));
    let id = start(&mut c).await;
    until(&mut c, &id, &["waiting"]).await;
    let pids = std::fs::read_to_string(dir.join("pids")).unwrap();
    assert!(pids.split_whitespace().all(|pid| !dead(pid)));
    ask(&mut c, "signin.cancel", json!({"id": id}))
        .await
        .unwrap();
    for _ in 0..200 {
        if pids.split_whitespace().all(dead) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("still running: {pids}");
}
