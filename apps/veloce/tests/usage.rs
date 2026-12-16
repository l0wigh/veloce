//! `veloce usage` on a test database, and the prices kept by `provider models`.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{Value, json};
use veloce_memory::{Store, UsageRow};

fn home(test: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("veloce-cli-usage-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn veloce(home: &Path, args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_veloce"))
        .args(args)
        .env("VELOCE_HOME", home)
        .env("XDG_CACHE_HOME", home.join("cache"))
        .env("LANG", "C")
        .env("LC_ALL", "C")
        .current_dir(home)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn usage_is_filtered_grouped_and_marked_partial() {
    let home = home("report");
    let store = Store::open(&home.join("veloce.db")).unwrap();
    let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_secs() as i64;
    for (bot, model, room, conv, age_days, cost) in [
        ("a", "m", None, Some(1), 0, Some(1_500_000)),
        ("a", "m", None, Some(1), 0, None),
        ("b", "n", Some("r"), None, 0, Some(250_000)),
        ("a", "m", None, Some(2), 10, Some(1_000_000)),
        ("a", "m", None, Some(2), 40, Some(9_000_000)),
    ] {
        store
            .record_usage(&UsageRow {
                created: now - age_days * 86_400,
                bot: bot.into(),
                model: model.into(),
                room: room.map(str::to_owned),
                conversation: conv,
                input: 10,
                output: 1,
                cost_microusd: cost,
                ..UsageRow::default()
            })
            .unwrap();
    }
    drop(store);

    let report = |args: &[&str]| -> Value {
        let args: Vec<&str> = ["usage", "--json"].iter().chain(args).copied().collect();
        serde_json::from_str(&veloce(&home, &args)).unwrap()
    };
    // 30 days by bot and model.
    let all = report(&[]);
    assert_eq!(all["total"]["calls"], json!(4));
    assert_eq!(all["total"]["cost_usd"], json!(2.75));
    assert_eq!(all["total"]["partial"], json!(true));
    let first = &all["groups"][0];
    assert_eq!((&first["bot"], &first["model"]), (&json!("a"), &json!("m")));
    assert_eq!(first["unpriced_calls"], json!(1));
    assert_eq!(all["groups"][1]["partial"], json!(false));

    assert_eq!(report(&["--since", "7d"])["total"]["calls"], json!(3));
    assert_eq!(report(&["--bot", "b"])["total"]["cost_usd"], json!(0.25));
    assert_eq!(report(&["--room", "r"])["total"]["calls"], json!(1));
    assert_eq!(report(&["--conv", "2"])["total"]["cost_usd"], json!(1.0));
    let rooms = report(&["--by", "room"]);
    assert_eq!(rooms["groups"][0]["room"], Value::Null);
    assert_eq!(rooms["groups"][1]["room"], json!("r"));
    for by in ["bot", "model", "provider", "conv", "day"] {
        assert!(report(&["--by", by])["groups"][0].get(by).is_some(), "{by}");
    }

    let table = veloce(&home, &["usage"]);
    assert!(table.contains("≥ $2.5000"), "{table}");
    assert!(table.contains("≥ $2.7500"), "{table}");
    assert!(table.contains("Partial cost"), "{table}");
    assert!(veloce(&home, &["usage", "--bot", "none"]).contains("No usage"));

    // `serve` gives the same figures, with the same filters.
    let mut serve = Command::new(env!("CARGO_BIN_EXE_veloce"))
        .args(["serve", "--stdio"])
        .env("VELOCE_HOME", &home)
        .env("XDG_CACHE_HOME", home.join("cache"))
        .current_dir(&home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = serve.stdin.take().unwrap();
    let mut output = BufReader::new(serve.stdout.take().unwrap()).lines();
    let mut call = |params: Value| -> Value {
        let request = json!({"jsonrpc": "2.0", "id": 1, "method": "usage.summary",
                             "params": params});
        writeln!(input, "{request}").unwrap();
        serde_json::from_str(&output.next().unwrap().unwrap()).unwrap()
    };
    for (params, args) in [
        (Value::Null, &[] as &[&str]),
        (
            json!({"since": "7d", "by": "room"}),
            &["--since", "7d", "--by", "room"],
        ),
        (json!({"bot": "b"}), &["--bot", "b"]),
        (json!({"room": "r"}), &["--room", "r"]),
        (json!({"conversation": 2}), &["--conv", "2"]),
    ] {
        let result = call(params)["result"].clone();
        let expected = report(args);
        assert_eq!(result["groups"], expected["groups"], "{args:?}");
        assert_eq!(result["total"], expected["total"], "{args:?}");
    }
    for bad in [
        json!({"since": "x"}),
        json!({"bot": 5}),
        json!({"conversation": "2"}),
    ] {
        assert!(call(bad.clone())["error"].is_object(), "{bad}");
    }
    drop(input);
    assert!(serve.wait().unwrap().success());
}

#[test]
fn listing_models_keeps_their_prices() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let _ = socket.read(&mut [0; 4096]).unwrap();
        let body =
            r#"{"data":[{"id":"m","cost":{"text":{"input":{"price":1},"output":{"price":2}}}}]}"#;
        let head = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\
             connection: close\r\n\r\n",
            body.len()
        );
        socket.write_all((head + body).as_bytes()).unwrap();
    });
    let home = home("models");
    let config = format!("[providers.p]\nkind='openai'\nbase_url='{url}'\n");
    std::fs::write(home.join("config.toml"), config).unwrap();
    assert_eq!(veloce(&home, &["provider", "models", "p"]), "m\n");
    server.join().unwrap();
    let text = std::fs::read_to_string(home.join("prices/p.json")).unwrap();
    let kept: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(kept["models"]["m"]["text"]["output"]["price"], json!(2));
}

#[test]
fn removing_a_conversation_removes_its_copies() {
    let home = home("conv-rm");
    let store = Store::open(&home.join("veloce.db")).unwrap();
    let id = store.create_conversation("a", None).unwrap().id;
    drop(store);
    let cache = home.join("cache/veloce/attachments");
    let copies = cache.join(format!("conv-{id}"));
    std::fs::create_dir_all(&copies).unwrap();
    std::fs::write(cache.join("kept"), "").unwrap();
    veloce(&home, &["conv", "rm", &id.to_string(), "--yes"]);
    assert!(!copies.exists() && cache.join("kept").exists());
}
