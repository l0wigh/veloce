//! `provider.check_key` and `provider.local`, with providers played on 127.0.0.1.

use std::path::PathBuf;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use veloce_core::Team;

use super::*;
use crate::voice::fake::{self, Fake};

const OK: &str = "HTTP/1.1 200 OK\r\nContent-Type: application/json";
const DENIED: &str = "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json";
const KEY: &str = "sk-given-0123456789wxyz";
const LIST: &str = r#"{"data": [{"id": "a"}]}"#;

struct Home(PathBuf);

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn config(name: &str, text: &str) -> (Home, Config) {
    let dir = std::env::temp_dir().join(format!("veloce-check-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("config.toml"), text).unwrap();
    let config = Team::new(dir.clone(), None, None).config().unwrap();
    (Home(dir), config)
}

fn declared(kind: &str, url: &str) -> String {
    format!(
        "[providers.t]\nkind = \"{kind}\"\nbase_url = \"{url}\"\n\
         api_key_env = \"ONB_TEST_CHECK_API_KEY\"\n"
    )
}

async fn check(name: &str, kind: &str, url: &str) -> KeyCheck {
    let (_home, config) = config(name, &declared(kind, url));
    check_key(&config, "t", KEY, Duration::from_millis(500))
        .await
        .unwrap()
}

/// Answers by what each request holds: the first rule found wins.
async fn serve(rules: Vec<(&'static str, &'static str, String)>) -> Fake {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let asked: std::sync::Arc<std::sync::Mutex<Vec<fake::Asked>>> = Default::default();
    let log = asked.clone();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let mut buffer = [0u8; 8192];
            let n = stream.read(&mut buffer).await.unwrap_or(0);
            let head = String::from_utf8_lossy(&buffer[..n]).into_owned();
            let (status, body) = rules
                .iter()
                .find(|(part, _, _)| head.contains(part))
                .map_or(("HTTP/1.1 404 Not Found", ""), |(_, s, b)| (*s, b.as_str()));
            let answer = format!(
                "{status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            log.lock().unwrap().push(fake::Asked { head, body: vec![] });
            let _ = stream.write_all(answer.as_bytes()).await;
            let _ = stream.shutdown().await;
        }
    });
    Fake {
        url,
        asked,
        dropped: Default::default(),
    }
}

/// A list that wants the key.
async fn private() -> Fake {
    serve(vec![(KEY, OK, LIST.into()), ("GET /", DENIED, "{}".into())]).await
}

#[tokio::test]
async fn a_good_key_is_valid_and_stored_nowhere() {
    let fake = private().await;
    let (home, config) = config("good", &declared("openai", &fake.url));
    let given = format!("  {KEY} \n");
    let checked = check_key(&config, "t", &given, KEY_TIMEOUT).await.unwrap();
    assert_eq!(checked, verdict(KeyVerdict::Valid, None));
    assert!(!home.0.join("env").exists());
    assert_eq!(veloce_core::config::secret("ONB_TEST_CHECK_API_KEY"), None);
    let asked = fake.asked.lock().unwrap();
    assert!(asked[0].head.starts_with("GET /models "));
}

#[tokio::test]
async fn the_stored_key_never_stands_in() {
    let stored = "sk-stored-9876543210";
    let fake = serve(vec![
        (stored, OK, LIST.into()),
        ("GET /", DENIED, "{}".into()),
    ])
    .await;
    let text = declared("openai", &fake.url).replace("CHECK_API_KEY", "STORED_API_KEY");
    let (home, config) = config("stored", &text);
    setup::store_key(&home.0, "ONB_TEST_STORED_API_KEY", stored).unwrap();
    let checked = check_key(&config, "t", KEY, KEY_TIMEOUT).await.unwrap();
    assert_eq!(checked.verdict, KeyVerdict::Refused);
    let asked = fake.asked.lock().unwrap();
    assert!(asked.iter().all(|a| !a.head.contains(stored)));
    let env = std::fs::read_to_string(home.0.join("env")).unwrap();
    assert!(!env.contains(KEY));
}

#[tokio::test]
async fn refusals_and_failures_differ() {
    let bad = "HTTP/1.1 400 Bad Request";
    let gemini = r#"{"error": {"message": "no", "details": [{"reason": "API_KEY_INVALID"}]}}"#;
    for (name, kind, status, body, expected) in [
        ("401", "openai", DENIED, "{}", KeyVerdict::Refused),
        (
            "403",
            "anthropic",
            "HTTP/1.1 403 Forbidden",
            "{}",
            KeyVerdict::Unknown,
        ),
        (
            "restricted",
            "openai",
            DENIED,
            r#"{"error": {"message": "Missing scopes: api.model.read"}}"#,
            KeyVerdict::Unknown,
        ),
        ("gemini", "gemini", bad, gemini, KeyVerdict::Refused),
        ("400", "gemini", bad, "{}", KeyVerdict::Unknown),
        (
            "429",
            "openai",
            "HTTP/1.1 429 Too Many",
            "{}",
            KeyVerdict::Unknown,
        ),
        (
            "404",
            "openai",
            "HTTP/1.1 404 Not Found",
            "{}",
            KeyVerdict::Unknown,
        ),
        (
            "500",
            "openai",
            "HTTP/1.1 500 Oops",
            "x",
            KeyVerdict::Unreachable,
        ),
        ("page", "openai", OK, "<html>", KeyVerdict::Unknown),
    ] {
        let fake = serve(vec![("GET /", status, body.into())]).await;
        assert_eq!(
            check(name, kind, &fake.url).await.verdict,
            expected,
            "{name}"
        );
    }
}

#[tokio::test]
async fn a_closed_port_and_a_silence_are_unreachable() {
    let closed = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://{}", listener.local_addr().unwrap())
    };
    let silent = TcpListener::bind("127.0.0.1:0").await.unwrap();
    // Kept open and never accepted: nothing answers.
    let quiet = format!("http://{}", silent.local_addr().unwrap());
    for (name, url) in [("closed", closed), ("silent", quiet)] {
        let checked = check(name, "openai", &url).await;
        assert_eq!(checked.verdict, KeyVerdict::Unreachable, "{name}");
        assert!(!checked.detail.unwrap_or_default().contains(KEY));
    }
}

#[tokio::test]
async fn a_public_list_proves_nothing() {
    let fake = serve(vec![("GET /", OK, LIST.into())]).await;
    let checked = check("public", "openai", &fake.url).await;
    assert_eq!(checked.verdict, KeyVerdict::Unknown);
    let asked = fake.asked.lock().unwrap();
    assert_eq!(asked.len(), 2);
    assert!(!asked[1].head.contains(KEY));
}

#[tokio::test]
async fn a_quoted_key_is_masked() {
    let body = format!(r#"{{"error": {{"message": "bad {KEY} or sk-giv...wxyz or \"{KEY}\""}}}}"#);
    let fake = serve(vec![("GET /", DENIED, body)]).await;
    let detail = check("quoted", "openai", &fake.url).await.detail.unwrap();
    assert!(detail.starts_with("HTTP 401 bad *** or ***"), "{detail}");
    assert!(
        !detail.contains("sk-giv") && !detail.contains("wxyz"),
        "{detail}"
    );
}

#[tokio::test]
async fn a_redirection_takes_no_key_elsewhere() {
    let elsewhere = fake::serve(OK, vec![LIST.into()], Duration::ZERO).await;
    for (name, kind) in [("moved-a", "anthropic"), ("moved-g", "gemini")] {
        let head = format!("HTTP/1.1 302 Found\r\nLocation: {}/models", elsewhere.url);
        let fake = fake::serve(&head, vec![], Duration::ZERO).await;
        let checked = check(name, kind, &fake.url).await;
        assert_eq!(checked.verdict, KeyVerdict::Unknown);
    }
    assert!(elsewhere.asked.lock().unwrap().is_empty());
}

#[tokio::test]
async fn nothing_is_asked_for_a_key_that_cannot_be() {
    let fake = private().await;
    let (_home, config) = config("bad", &declared("openai", &fake.url));
    let long = "a".repeat(100_000);
    for (provider, key) in [
        ("t", " "),
        ("t", "sk\0x"),
        ("t", "sk-1\nx"),
        ("t", long.as_str()),
        ("nowhere", KEY),
        ("ollama", KEY),
        ("claude-code", KEY),
    ] {
        let error = check_key(&config, provider, key, KEY_TIMEOUT).await;
        assert!(!error.unwrap_err().to_string().contains(KEY));
    }
    assert!(fake.asked.lock().unwrap().is_empty());
}

#[test]
fn only_openrouter_itself_is_openrouter() {
    assert!(is_openrouter("https://openrouter.ai/api/v1"));
    assert!(!is_openrouter("http://openrouter.ai/api/v1"));
    assert!(!is_openrouter("https://openrouter.ai.example.org/api/v1"));
}

async fn ollama(name: &str, url: &str) -> Vec<LocalProvider> {
    let text = format!("[providers.ollama]\nkind = \"openai\"\nbase_url = \"{url}/v1\"\n");
    let (_home, config) = config(name, &text);
    local(&config, Duration::from_millis(500)).await
}

#[tokio::test]
async fn ollama_is_listed_when_it_has_a_model() {
    let list = r#"{"data": [{"id": "talk:latest"}, {"id": "embed:latest"}]}"#;
    let tags = r#"{"models": [{"name": "talk:latest", "capabilities": ["completion"]},
        {"name": "embed:latest", "capabilities": ["embedding"]}]}"#;
    let fake = serve(vec![
        ("GET /v1/models ", OK, list.into()),
        ("GET /api/tags ", OK, tags.into()),
    ])
    .await;
    let found = ollama("here", &fake.url).await;
    assert_eq!(found[0].provider, "ollama");
    assert_eq!(found[0].models, ["talk:latest"]);
    // Without `/api/tags`, all of them.
    let fake = serve(vec![("GET /v1/models ", OK, list.into())]).await;
    assert_eq!(ollama("plain", &fake.url).await[0].models.len(), 2);
}

#[tokio::test]
async fn an_empty_or_absent_ollama_is_not_listed() {
    for (name, status, body) in [
        ("empty", OK, r#"{"data": []}"#),
        ("null", OK, r#"{"data": null}"#),
        ("broken", "HTTP/1.1 500 Oops", "x"),
    ] {
        let fake = serve(vec![("GET /", status, body.into())]).await;
        assert!(ollama(name, &fake.url).await.is_empty(), "{name}");
    }
    let closed = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://{}", listener.local_addr().unwrap())
    };
    assert!(ollama("absent", &closed).await.is_empty());
}
