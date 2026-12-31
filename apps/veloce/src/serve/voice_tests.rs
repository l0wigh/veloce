//! `voice.*` and `/api/voice/*`, with an engine played on 127.0.0.1.

use std::time::Duration;

use futures::SinkExt;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_tungstenite::tungstenite::Message as Frame;
use veloce_proto::VoicePackage;

use super::tests::{Running, TOKEN, json_of, start_with, status};
use super::*;
use crate::voice::catalog;
use crate::voice::fake::{self, Fake, wav_header};

/// A server whose config holds `[voice]`, and the headers of a paired device.
async fn with_config(name: &str, config: &str) -> (Running, String) {
    let server = start_with(name, None).await;
    std::fs::write(server.folder.join("config.toml"), config).unwrap();
    let store = server.server.hub.team().store.clone().unwrap();
    let pairing = store.create_pairing(Duration::from_secs(60)).unwrap();
    let (token, _) = store.redeem_pairing(&pairing.secret, "phone").unwrap();
    let headers = format!(
        "Origin: http://{}\r\nCookie: {COOKIE}={token}\r\n",
        server.host()
    );
    (server, headers)
}

fn openai(side: &str, fake: &Fake) -> String {
    format!(
        "[voice.{side}]\nengine = \"openai\"\nurl = \"{}/v1/\"\n",
        fake.url
    )
}

/// The status, the headers and the body, chunks joined.
async fn post(server: &Running, path: &str, headers: &str, body: &[u8]) -> (u16, String, Vec<u8>) {
    let mut stream = TcpStream::connect(("127.0.0.1", server.port))
        .await
        .unwrap();
    let head = format!(
        "POST {path} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nContent-Length: {}\r\n{headers}\r\n",
        server.host(),
        body.len()
    );
    stream.write_all(head.as_bytes()).await.unwrap();
    // Refused before it is read, the rest cannot be written.
    let _ = stream.write_all(body).await;
    let mut all = Vec::new();
    let read = timeout(Duration::from_secs(10), stream.read_to_end(&mut all));
    let _ = read.await.unwrap();
    let split = all.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
    let head = String::from_utf8_lossy(&all[..split]).to_lowercase();
    let mut rest = &all[split..];
    if !head.contains("transfer-encoding: chunked") {
        return (status(&head), head, rest.to_vec());
    }
    let mut body = Vec::new();
    while let Some(end) = rest.windows(2).position(|w| w == b"\r\n") {
        let size = std::str::from_utf8(&rest[..end]).unwrap();
        let size = usize::from_str_radix(size, 16).unwrap();
        if size == 0 {
            break;
        }
        body.extend_from_slice(&rest[end + 2..end + 2 + size]);
        rest = &rest[end + 4 + size..];
    }
    (status(&head), head, body)
}

fn error(body: &[u8]) -> String {
    let body: Value = serde_json::from_slice(body).unwrap();
    body["error"].as_str().unwrap().to_owned()
}

const HEAR: &str = "/api/voice/transcribe?language=fr";
const SAY: &str = "/api/voice/speak";
const JSON_OK: &str = "HTTP/1.1 200 OK\r\nContent-Type: application/json";

#[tokio::test]
async fn only_paired_devices_are_heard() {
    let fake = fake::serve(JSON_OK, vec![b"{\"text\":\"x\"}".to_vec()], Duration::ZERO).await;
    let (server, both) = with_config("voice-access", &openai("input", &fake)).await;
    let origin = format!("Origin: http://{}\r\n", server.host());
    let cookie = both.split_once("\r\n").unwrap().1;
    let foreign = format!("Origin: https://evil.example\r\n{cookie}");
    let bearer = format!("{origin}Authorization: Bearer {TOKEN}\r\n");
    for path in [HEAR, SAY] {
        assert_eq!(post(&server, path, &origin, b"{}").await.0, 401);
        assert_eq!(post(&server, path, &bearer, b"{}").await.0, 401);
        assert_eq!(post(&server, path, cookie, b"{}").await.0, 403);
        assert_eq!(post(&server, path, &foreign, b"{}").await.0, 403);
        assert_eq!(status(&server.get(path, cookie).await), 405);
    }
    let long = vec![0; MAX_WAV + 1];
    assert_eq!(post(&server, HEAR, &both, &long).await.0, 413);
    let long = json!({"text": "a".repeat(2001)}).to_string();
    assert_eq!(post(&server, SAY, &both, long.as_bytes()).await.0, 413);
    assert_eq!(post(&server, SAY, &both, b"{\"text\": \" \"}").await.0, 400);
    assert!(fake.asked.lock().unwrap().is_empty());
}

#[tokio::test]
async fn sound_becomes_text() {
    let answer = "{\"text\": \" Bonjour. \"}".as_bytes().to_vec();
    let fake = fake::serve(JSON_OK, vec![answer], Duration::ZERO).await;
    let (server, both) = with_config("voice-hear", &openai("input", &fake)).await;
    let mut wav = wav_header(16_000, 1, 16);
    wav.extend([1u8; 32_000]);
    let (code, _, body) = post(&server, HEAR, &both, &wav).await;
    assert_eq!(code, 200, "{}", String::from_utf8_lossy(&body));
    assert_eq!(
        serde_json::from_slice::<Value>(&body).unwrap(),
        json!({"text": "Bonjour."})
    );
    let asked = fake.asked.lock().unwrap()[0].clone();
    assert!(
        asked.head.starts_with("POST /v1/audio/transcriptions "),
        "{}",
        asked.head
    );
    // Neither the cookie nor anything of the browser follows.
    assert!(!asked.head.contains(COOKIE) && !asked.head.to_lowercase().contains("origin"));
}

#[tokio::test]
async fn text_becomes_sound() {
    let sound = vec![wav_header(22_050, 1, 16), vec![1, 0, 2], vec![0, 3, 0]];
    let head = "HTTP/1.1 200 OK\r\nContent-Type: audio/wav";
    let fake = fake::serve(head, sound, Duration::from_millis(20)).await;
    let (server, both) = with_config("voice-say", &openai("output", &fake)).await;
    let (code, head, body) = post(&server, SAY, &both, "{\"text\": \"Ça va ?\"}".as_bytes()).await;
    assert_eq!(code, 200, "{}", String::from_utf8_lossy(&body));
    assert!(
        head.contains("x-sample-rate: 22050") && head.contains("no-store"),
        "{head}"
    );
    assert_eq!(body, [1, 0, 2, 0, 3, 0]);
}

#[tokio::test]
async fn what_is_missing_and_what_is_broken_differ() {
    let down = "HTTP/1.1 500 Internal Server Error";
    let fake = fake::serve(down, vec![b"oops".to_vec()], Duration::ZERO).await;
    let (server, both) = with_config("voice-errors", "").await;
    let set = |text: &str| std::fs::write(server.folder.join("config.toml"), text).unwrap();
    let say = b"{\"text\": \"a\"}";
    // Nothing is installed, and nothing else is tried in its place.
    let (code, _, body) = post(&server, SAY, &both, say).await;
    assert_eq!(code, 409);
    assert!(error(&body).contains("Pocket TTS"));
    let (code, _, body) = post(&server, HEAR, &both, b"wav").await;
    assert_eq!(code, 409);
    assert!(error(&body).contains("TinyASR"));
    // The one chosen is the one named.
    set("[voice.input]\npackage = \"whisper\"\n");
    let (_, _, body) = post(&server, HEAR, &both, b"wav").await;
    assert!(error(&body).contains("Whisper"));
    set("[voice.output]\nengine = \"browser\"\n");
    assert_eq!(post(&server, SAY, &both, say).await.0, 409);
    set("[voice.output]\nengine = \"openai\"\n");
    assert_eq!(post(&server, SAY, &both, say).await.0, 409);
    let key = "VELOCE_TEST_KEY_THAT_IS_NOT_SET";
    set(&format!(
        "{}api_key_env = \"{key}\"\n",
        openai("output", &fake)
    ));
    let (code, _, body) = post(&server, SAY, &both, say).await;
    assert_eq!(code, 409);
    assert!(error(&body).contains(key));
    assert!(fake.asked.lock().unwrap().is_empty());
    set(&openai("output", &fake));
    assert_eq!(post(&server, SAY, &both, say).await.0, 502);
}

#[tokio::test]
async fn settings_are_kept_and_told_to_everyone() {
    let (server, both) = with_config("voice-set", "# mine\nlanguage = \"fr\"\n").await;
    let cookie = both.split("Cookie: ").nth(1).unwrap().trim().to_owned();
    let origin = format!("http://{}", server.host());
    let device = [("origin", origin), ("cookie", cookie)];
    let mut one = server.socket("/ws", &device).await.unwrap();
    let mut two = server.socket("/ws", &device).await.unwrap();
    let ask = |id: u32, method: &str, params: Value| {
        let request = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        Frame::text(request.to_string())
    };
    // Both are known to listen once they have an answer.
    two.send(ask(1, "server.hello", json!({}))).await.unwrap();
    let hello = json_of(&mut two).await;
    let known = hello["result"]["capabilities"].as_array().unwrap();
    for method in voice::METHODS {
        assert!(known.iter().any(|k| k == method), "{method}");
    }
    one.send(ask(1, "voice.status", json!({}))).await.unwrap();
    let now = json_of(&mut one).await["result"].clone();
    assert_eq!(now["input"], json!({"engine": "local"}));
    let packages = now["packages"].as_array().unwrap();
    let slugs: Vec<_> = packages.iter().map(|p| &p["package"]).collect();
    assert_eq!(slugs, ["tinyasr", "whisper", "pocket", "pocket_english"]);
    assert!(now["listens"].is_null(), "nothing is installed");
    let side = json!({"engine": "openai", "url": " https://a.example/v1 ", "model": ""});
    one.send(ask(2, "voice.set", json!({"input": side})))
        .await
        .unwrap();
    let told = json_of(&mut two).await;
    assert_eq!(told["method"], "voice");
    let expected = json!({"engine": "openai", "url": "https://a.example/v1"});
    assert_eq!(told["params"]["input"], expected);
    assert_eq!(told["params"]["output"], json!({"engine": "local"}));
    let text = std::fs::read_to_string(server.folder.join("config.toml")).unwrap();
    assert!(text.starts_with("# mine\nlanguage = \"fr\"\n"), "{text}");
    // What speaks cannot listen.
    let side = json!({"engine": "local", "package": "pocket"});
    one.send(ask(9, "voice.set", json!({"input": side})))
        .await
        .unwrap();
    loop {
        let answer = json_of(&mut one).await;
        if answer["id"] == 9 {
            assert!(answer["error"].is_object(), "{answer}");
            break;
        }
    }
    // Refused, and nothing changes.
    for (id, url) in [(3, "ftp://a.example"), (4, "a.example/v1"), (5, "")] {
        let side = json!({"engine": "openai", "url": url});
        one.send(ask(id, "voice.set", json!({"output": side})))
            .await
            .unwrap();
        loop {
            let answer = json_of(&mut one).await;
            if answer["id"] == id {
                assert!(answer["error"].is_object(), "{answer}");
                break;
            }
        }
    }
    let after = std::fs::read_to_string(server.folder.join("config.toml")).unwrap();
    assert_eq!(text, after);
    // Only what the catalog holds may be installed.
    one.send(ask(6, "voice.install", json!({"package": "../evil"})))
        .await
        .unwrap();
    assert!(json_of(&mut one).await["error"].is_object());
}

#[tokio::test]
async fn a_call_that_begins_is_told_to_everyone() {
    let (server, _) = with_config("voice-call", "").await;
    let mut notices = server.server.notices.subscribe();
    let (out, _kept) = tokio::sync::mpsc::channel(8);
    let mut client = super::super::rpc::Client::new(server.server.clone(), out, None);
    let warm = |call: &str| {
        json!({"jsonrpc": "2.0", "id": 1, "method": "voice.warm", "params": {"call": call}})
            .to_string()
    };
    client.handle(&warm(&"x".repeat(65))).await;
    client.handle(&warm("one")).await;
    let told = timeout(Duration::from_secs(5), notices.recv()).await;
    let Notice::Call(call) = told.unwrap().unwrap() else {
        panic!("another notice");
    };
    assert_eq!(call, "one", "the name too long was refused");
}

/// Installs, as far as the server can tell, a Pocket TTS played by this test
/// program: each package says which model was asked.
fn install_pocket(server: &Running, ids: &[VoicePackage]) {
    use std::os::unix::fs::PermissionsExt;
    let root = server.folder.join("voice");
    for id in ids {
        let dir = root.join(catalog::slug(*id));
        std::fs::create_dir_all(dir.join("voices")).unwrap();
        std::fs::write(dir.join("version"), catalog::package(*id).version).unwrap();
    }
    let test = std::env::current_exe().unwrap();
    let text = format!(
        "#!/bin/sh\n\
         while [ $# -gt 0 ]; do case $1 in --port) port=$2;; --config) config=$2;; esac; shift; done\n\
         VELOCE_FAKE_ENGINE=speak FAKE_PORT=$port FAKE_CONFIG=${{config##*/}} \
         exec '{}' --ignored --nocapture --exact voice::engine::tests::fake_engine\n",
        test.display()
    );
    for id in ids {
        let script = root.join(catalog::slug(*id)).join(catalog::PROGRAM);
        std::fs::write(&script, &text).unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

/// What the fake engines were asked, in the order of the sound.
async fn said(server: &Running, headers: &str, asked: Value) -> Vec<(String, String)> {
    let body = asked.to_string();
    let (code, _, sound) = post(server, SAY, headers, body.as_bytes()).await;
    assert_eq!(code, 200, "{}", String::from_utf8_lossy(&sound));
    String::from_utf8(sound)
        .unwrap()
        .split(';')
        .filter_map(|part| part.split_once('|'))
        .map(|(config, form)| (config.to_owned(), form.to_owned()))
        .collect()
}

/// The voice a form asks for: none is the default one of the engine.
fn voice_of(form: &str) -> Option<&str> {
    let url = form.split_once("&voice_url=")?.1;
    url.rsplit("%2F").next()?.strip_suffix(".safetensors")
}

#[cfg(unix)]
#[tokio::test]
async fn each_bot_speaks_with_its_voice() {
    let (server, both) = with_config("voice-bots", "").await;
    install_pocket(&server, &[VoicePackage::Pocket]);
    let bots = server.folder.join("bots");
    std::fs::create_dir_all(&bots).unwrap();
    for (name, voice) in [
        ("jo", "voice = \"jean\""),
        ("typo", "voice = \"jaen\""),
        ("mute", ""),
    ] {
        let text = format!("name = \"{name}\"\nprovider = \"anthropic\"\nmodel = \"m\"\n{voice}\n");
        std::fs::write(bots.join(format!("{name}.toml")), text).unwrap();
    }
    let of = async |asked: Value| {
        let parts = said(&server, &both, asked).await;
        assert_eq!(parts.len(), 1);
        voice_of(&parts[0].1).map(str::to_owned)
    };
    assert_eq!(
        of(json!({"text": "a", "bot": "jo"})).await.as_deref(),
        Some("jean")
    );
    // A name unknown in a file, a bot without voice, an unknown one, none.
    for bot in ["typo", "mute", "nobody"] {
        assert_eq!(of(json!({"text": "a", "bot": bot})).await, None, "{bot}");
    }
    assert_eq!(of(json!({"text": "a"})).await, None);
    // The general voice, for who has none; the one asked wins over all.
    std::fs::write(
        server.folder.join("config.toml"),
        "[voice.output]\nvoice = \"marius\"\n",
    )
    .unwrap();
    assert_eq!(
        of(json!({"text": "a", "bot": "typo"})).await.as_deref(),
        Some("marius")
    );
    assert_eq!(
        of(json!({"text": "a", "bot": "jo"})).await.as_deref(),
        Some("jean")
    );
    let asked = json!({"text": "a", "bot": "jo", "voice": "cosette"});
    assert_eq!(of(asked).await.as_deref(), Some("cosette"));
    // The default voice asked for is the default one.
    assert_eq!(of(json!({"text": "a", "voice": "estelle"})).await, None);
    for voice in [json!("../estelle"), json!("jaen"), json!(3)] {
        let body = json!({"text": "a", "voice": voice}).to_string();
        assert_eq!(post(&server, SAY, &both, body.as_bytes()).await.0, 400);
    }
    server.server.voice.shutdown().await;
}

#[cfg(unix)]
#[tokio::test]
async fn english_is_said_by_its_own_engine_if_installed() {
    let (server, both) = with_config("voice-english", "").await;
    install_pocket(&server, &[VoicePackage::Pocket]);
    let text = "Il a dit « the file is not here » hier.";
    let engines = &server.server.voice.engines;
    // Not installed: the French engine says it all.
    let parts = said(&server, &both, json!({"text": text})).await;
    assert_eq!(parts.len(), 1, "{parts:?}");
    assert_eq!(parts[0].0, "french.yaml");
    install_pocket(
        &server,
        &[VoicePackage::Pocket, VoicePackage::PocketEnglish],
    );
    said(&server, &both, json!({"text": "Bonjour."})).await;
    assert!(!engines.running(VoicePackage::PocketEnglish).await);
    let parts = said(&server, &both, json!({"text": text, "voice": "jean"})).await;
    let configs: Vec<&str> = parts.iter().map(|p| p.0.as_str()).collect();
    assert_eq!(configs, ["french.yaml", "english.yaml", "french.yaml"]);
    assert!(
        parts.iter().all(|p| voice_of(&p.1) == Some("jean")),
        "{parts:?}"
    );
    assert!(parts[0].1.contains("voice_url=") && parts[0].1.contains("%2Fpocket%2F"));
    assert!(parts[1].1.contains("%2Fpocket-english%2F"), "{parts:?}");
    assert!(engines.running(VoicePackage::PocketEnglish).await);
    server.server.voice.shutdown().await;
    assert!(!engines.running(VoicePackage::PocketEnglish).await);
}

#[cfg(unix)]
#[tokio::test]
async fn english_alone_says_it_all() {
    let (server, both) = with_config("voice-english-alone", "").await;
    install_pocket(&server, &[VoicePackage::PocketEnglish]);
    let parts = said(
        &server,
        &both,
        json!({"text": "Bonjour. How are you today?"}),
    )
    .await;
    assert_eq!(parts.len(), 1, "{parts:?}");
    assert_eq!(parts[0].0, "english.yaml");
    server.server.voice.shutdown().await;
}

#[tokio::test]
async fn an_installation_is_given_up_when_removed() {
    let (server, _) = with_config("voice-cancel", "").await;
    let (out, mut answers) = tokio::sync::mpsc::channel(8);
    let mut client = super::super::rpc::Client::new(server.server.clone(), out, None);
    let voice = &server.server.voice;
    let id = VoicePackage::PocketEnglish;
    let state = veloce_proto::VoiceInstall::Installing { received: 5 };
    voice.installs().insert(id, state);
    let (held, ended) = tokio::sync::oneshot::channel::<()>();
    let download = tokio::spawn(async move {
        let _held = held;
        std::future::pending::<()>().await;
    });
    voice.downloads().insert(id, download);
    let ask = json!({"jsonrpc": "2.0", "id": 1, "method": "voice.remove",
        "params": {"package": "pocket_english"}});
    client.handle(&ask.to_string()).await;
    assert!(answers.recv().await.is_some());
    assert!(!voice.installing(id));
    let gone = timeout(Duration::from_secs(5), ended).await;
    assert!(gone.unwrap().is_err(), "the download went on");
}
