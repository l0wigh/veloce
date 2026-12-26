use tokio::io::{AsyncReadExt, AsyncWriteExt};
use veloce_proto::VoicePackage::{Pocket, PocketEnglish};

use super::*;

/// A root with the voice `jean` of both languages, and a file beside it.
fn root(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("veloce-files-{name}-{}", std::process::id()));
    for (slug, content) in [
        ("pocket", "french jean"),
        ("pocket-english", "english jean"),
    ] {
        let voices = root.join(slug).join("voices");
        std::fs::create_dir_all(&voices).unwrap();
        std::fs::write(voices.join("jean.safetensors"), content).unwrap();
        std::fs::write(root.join(slug).join("model.safetensors"), "secret").unwrap();
    }
    root
}

#[tokio::test]
async fn serves_the_voices_of_the_catalog() {
    let files = VoiceFiles::start(root("serves")).await.unwrap();
    for (id, said) in [(Pocket, "french jean"), (PocketEnglish, "english jean")] {
        let url = files.url_of(id, "jean");
        assert!(url.starts_with("http://127.0.0.1:"), "{url}");
        assert!(url.ends_with("/jean.safetensors"), "{url}");
        let answer = reqwest::get(&url).await.unwrap();
        assert_eq!(answer.text().await.unwrap(), said);
    }
}

#[tokio::test]
async fn refuses_every_other_name_and_path() {
    let files = VoiceFiles::start(root("refuses")).await.unwrap();
    let base = files.url_of(Pocket, "jean");
    let base = base.strip_suffix("/pocket/jean.safetensors").unwrap();
    let port: u16 = base.rsplit(':').next().unwrap().parse().unwrap();
    for (method, path) in [
        ("GET", "/pocket/nobody.safetensors"),
        ("GET", "/pocket/model.safetensors"),
        ("GET", "/pocket/../model.safetensors"),
        ("GET", "/pocket/%2e%2e/model.safetensors"),
        ("GET", "/pocket/voices/jean.safetensors"),
        ("GET", "/whisper/jean.safetensors"),
        ("GET", "/pocket/jean"),
        ("GET", "//etc/passwd"),
        ("POST", "/pocket/jean.safetensors"),
        // Known, but not there.
        ("GET", "/pocket/estelle.safetensors"),
    ] {
        // Written by hand: a client library would tidy the path.
        let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .unwrap();
        let request = format!(
            "{method} {path} HTTP/1.1\r\nHost: x\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).await.unwrap();
        assert!(
            answer.starts_with("HTTP/1.1 404"),
            "{method} {path}: {answer}"
        );
        assert!(!answer.contains("secret"));
    }
    assert!(resolve("/whisper/jean.safetensors").is_none());
}

#[tokio::test]
async fn ends_when_dropped() {
    let files = VoiceFiles::start(root("ends")).await.unwrap();
    let url = files.url_of(Pocket, "jean");
    drop(files);
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert!(reqwest::get(&url).await.is_err());
}

#[tokio::test]
async fn forgets_what_the_engines_cached_from_a_former_address() {
    let root = root("cache");
    let cache = root.join("pocket-english/cache/.cache/pocket_tts");
    std::fs::create_dir_all(&cache).unwrap();
    std::fs::write(cache.join("old.safetensors"), "old").unwrap();
    let _files = VoiceFiles::start(root.clone()).await.unwrap();
    assert!(!root.join("pocket-english/cache").exists());
    assert!(root.join("pocket-english/voices/jean.safetensors").exists());
}
