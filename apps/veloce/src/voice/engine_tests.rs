//! The fake engine is this test program itself, run on the ignored test
//! `fake_engine`: no other program is needed.

use std::sync::Arc;
use std::time::{Duration, Instant};

use veloce_proto::VoicePackage::{Pocket, Whisper};

use super::*;

const MODE: &str = "VELOCE_FAKE_ENGINE";

/// Not a test: the program that [`fake`] starts.
#[test]
#[ignore = "run by the other tests as a program of its own"]
fn fake_engine() {
    use std::io::{Read, Write};
    let Ok(mode) = std::env::var(MODE) else {
        return;
    };
    if mode == "broken" {
        eprintln!("loading\nmodel file is broken");
        std::process::exit(3);
    }
    let port = std::env::var("FAKE_PORT").unwrap();
    // Loads for a while, as a real one.
    std::thread::sleep(Duration::from_millis(150));
    let listener = std::net::TcpListener::bind(format!("127.0.0.1:{port}")).unwrap();
    for stream in listener.incoming() {
        let mut stream = stream.unwrap();
        let mut buffer = [0u8; 2048];
        let mut request = String::new();
        // To the end of the headers, then of the body they announce.
        loop {
            let n = stream.read(&mut buffer).unwrap_or(0);
            request.push_str(&String::from_utf8_lossy(&buffer[..n]));
            let whole = request.split_once("\r\n\r\n").is_some_and(|(head, body)| {
                let length = head
                    .lines()
                    .filter_map(|l| l.split_once(':'))
                    .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
                    .and_then(|(_, n)| n.trim().parse::<usize>().ok());
                body.len() >= length.unwrap_or(0)
            });
            if n == 0 || whole {
                break;
            }
        }
        let path = request.split(' ').nth(1).unwrap_or("/").to_owned();
        if path == "/die" {
            std::process::exit(1);
        }
        // Pocket TTS: its "sound" spells the model it was run with and what it
        // was asked.
        if mode == "speak" && path == "/tts" {
            let asked = request.split_once("\r\n\r\n").map_or("", |(_, body)| body);
            let mut said = format!("{}|{asked};", std::env::var("FAKE_CONFIG").unwrap());
            if said.len() % 2 == 1 {
                said.push(';');
            }
            let wav = [
                crate::voice::fake::wav_header(24_000, 1, 16),
                said.into_bytes(),
            ]
            .concat();
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                wav.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&wav);
            continue;
        }
        let body = match path.as_str() {
            "/pid" => std::process::id().to_string(),
            "/env" => std::env::vars().map(|(k, _)| k + "\n").collect(),
            _ => "ok".into(),
        };
        let _ = write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
    }
}

fn fake(mode: &str) -> Launch {
    let arg = |s: &str| OsString::from(s);
    Launch {
        program: std::env::current_exe().unwrap(),
        args: [
            "--ignored",
            "--nocapture",
            "--exact",
            "voice::engine::tests::fake_engine",
        ]
        .map(arg)
        .to_vec(),
        env: vec![(arg(MODE), arg(mode)), (arg("FAKE_PORT"), arg("{port}"))],
        ready: "/health".into(),
    }
}

async fn ask(lease: &Lease, path: &str) -> String {
    let answer = reqwest::get(format!("{}{path}", lease.url)).await.unwrap();
    answer.text().await.unwrap()
}

fn alive(pid: &str) -> bool {
    // A zombie has ended too.
    std::fs::read_to_string(format!("/proc/{pid}/stat"))
        .is_ok_and(|s| !s.rsplit(')').next().unwrap_or("").trim().starts_with('Z'))
}

async fn until(what: &str, mut done: impl AsyncFnMut() -> bool) {
    let start = Instant::now();
    while !done().await {
        assert!(start.elapsed() < Duration::from_secs(10), "never: {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn starts_once_and_is_shared() {
    let engines = Engines::new(IDLE);
    assert!(!engines.running(Whisper).await);
    // Three requests at once: one program.
    let (a, b, c) = tokio::join!(
        engines.get(Whisper, fake("a")),
        engines.get(Whisper, fake("a")),
        engines.get(Whisper, fake("a")),
    );
    let (a, b, c) = (a.unwrap(), b.unwrap(), c.unwrap());
    assert!(a.url.starts_with("http://127.0.0.1:"), "{}", a.url);
    assert!(!a.url.ends_with('/'));
    let pid = ask(&a, "/pid").await;
    assert_eq!(pid, ask(&b, "/pid").await);
    assert_eq!(pid, ask(&c, "/pid").await);
    // The other engine is another program, and runs beside it.
    let other = engines.get(Pocket, fake("a")).await.unwrap();
    assert_ne!(pid, ask(&other, "/pid").await);
    assert!(engines.running(Whisper).await && engines.running(Pocket).await);
    engines.shutdown().await;
    assert!(!engines.running(Whisper).await && !engines.running(Pocket).await);
    assert!(!alive(&pid), "ended with the server");
}

#[tokio::test]
async fn gets_no_variable_of_veloce() {
    let engines = Engines::new(IDLE);
    let lease = engines.get(Whisper, fake("a")).await.unwrap();
    let names = ask(&lease, "/env").await;
    assert!(names.lines().any(|n| n == MODE), "{names}");
    // `cargo test` sets it in this process.
    assert!(std::env::var_os("CARGO_MANIFEST_DIR").is_some());
    assert!(!names.contains("CARGO_MANIFEST_DIR"), "{names}");
    engines.shutdown().await;
}

#[tokio::test]
async fn another_launch_replaces_it() {
    let engines = Engines::new(IDLE);
    let first = engines.get(Pocket, fake("a")).await.unwrap();
    let pid = ask(&first, "/pid").await;
    drop(first);
    let second = engines.get(Pocket, fake("b")).await.unwrap();
    assert_ne!(pid, ask(&second, "/pid").await);
    until("the first one ended", async || !alive(&pid)).await;
    engines.shutdown().await;
}

#[tokio::test]
async fn stops_once_unused_but_not_while_used() {
    let engines = Engines::new(Duration::from_millis(400));
    let lease = engines.get(Whisper, fake("a")).await.unwrap();
    let pid = ask(&lease, "/pid").await;
    tokio::time::sleep(Duration::from_millis(1000)).await;
    assert!(alive(&pid), "in use");
    drop(lease);
    // Used again before the delay: it starts over.
    tokio::time::sleep(Duration::from_millis(250)).await;
    drop(engines.get(Whisper, fake("a")).await.unwrap());
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert!(alive(&pid), "used 250 ms ago");
    until("stopped", async || !alive(&pid)).await;
    until("known as stopped", async || !engines.running(Whisper).await).await;
    // And starts again when asked.
    let lease = engines.get(Whisper, fake("a")).await.unwrap();
    assert_ne!(pid, ask(&lease, "/pid").await);
    engines.shutdown().await;
}

#[tokio::test]
async fn a_dead_engine_is_started_again() {
    let engines = Engines::new(IDLE);
    let lease = engines.get(Whisper, fake("a")).await.unwrap();
    let pid = ask(&lease, "/pid").await;
    let _ = reqwest::get(format!("{}/die", lease.url)).await;
    until("dead", async || !engines.running(Whisper).await).await;
    let again = engines.get(Whisper, fake("a")).await.unwrap();
    assert_ne!(pid, ask(&again, "/pid").await);
    engines.shutdown().await;
}

#[tokio::test]
async fn a_failed_start_says_why_at_once() {
    let engines = Engines::new(IDLE);
    let start = Instant::now();
    let error = engines.get(Whisper, fake("broken")).await.err().unwrap();
    assert!(
        format!("{error:#}").contains("model file is broken"),
        "{error:#}"
    );
    // Does not wait for the whole delay of a start.
    assert!(start.elapsed() < Duration::from_secs(5));
    let mut missing = fake("a");
    missing.program = "/nowhere/engine".into();
    assert!(engines.get(Whisper, missing).await.is_err());
    // Neither prevents the next one.
    let lease = engines.get(Whisper, fake("a")).await.unwrap();
    assert_eq!(ask(&lease, "/x").await, "ok");
    engines.shutdown().await;
}

#[tokio::test]
async fn nothing_outlives_the_server() {
    let engines = Engines::new(IDLE);
    let lease = engines.get(Pocket, fake("a")).await.unwrap();
    let pid = ask(&lease, "/pid").await;
    engines.stop(Pocket).await;
    assert!(!alive(&pid), "stopped even in use");
    let lease = engines.get(Pocket, fake("a")).await.unwrap();
    let pid = ask(&lease, "/pid").await;
    drop(lease);
    assert_eq!(
        Arc::strong_count(&engines),
        1,
        "no task keeps the engines alive"
    );
    drop(engines);
    until("killed on drop", async || !alive(&pid)).await;
}
