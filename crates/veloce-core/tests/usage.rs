//! One row per model call.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};

use futures::stream;
use serde_json::{Value, json};
use veloce_core::limits::Limits;
use veloce_core::{Handle, Room, RoomMode, RoomSpec, Session, Store, Team, data};
use veloce_proto::{Command, Event, ToolCall, Usage};
use veloce_providers::{Chunk, ChunkStream, Provider, Request};

#[derive(Clone, Default)]
struct Script {
    /// `(tool, arguments)` to call before answering.
    calls: Arc<Mutex<VecDeque<(&'static str, Value)>>>,
}

impl Provider for Script {
    fn stream(&self, request: Request) -> ChunkStream {
        let chunk = match request.model.as_str() {
            "judge" => Chunk::Text(r#"{"allow": true, "reason": "fine"}"#.into()),
            "light" => Chunk::Text("summary".into()),
            _ => match self.calls.lock().unwrap().pop_front() {
                Some((name, arguments)) => Chunk::ToolCall(ToolCall {
                    id: "c".into(),
                    name: name.into(),
                    arguments,
                }),
                None => Chunk::Text("ok".into()),
            },
        };
        let done = Chunk::Done {
            usage: Usage {
                input_tokens: 100,
                output_tokens: 10,
                cache_read_tokens: 40,
                cache_write_tokens: 5,
            },
            stop_reason: None,
        };
        Box::pin(stream::iter([Ok(chunk), Ok(done)]))
    }
}

/// Bots `a`, with `extra` settings, and `b`.
fn team(test: &str, extra: &str) -> (Team, Script, Arc<Store>) {
    let root = std::env::temp_dir().join(format!("veloce-cost-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let home = root.join("home");
    std::fs::create_dir_all(home.join("bots")).unwrap();
    std::fs::create_dir_all(root.join("ws")).unwrap();
    std::fs::write(home.join("config.toml"), "[providers.s]\nkind='mock'\n").unwrap();
    for (name, extra) in [("a", extra), ("b", "")] {
        let spec = format!("name='{name}'\nprovider='s'\nmodel='m'\n{extra}");
        std::fs::write(home.join(format!("bots/{name}.toml")), spec).unwrap();
    }
    let script = Script::default();
    let shared = script.clone();
    let folder = root.join("ws").canonicalize().unwrap();
    let mut team = Team::new(home, None, Some(folder));
    team.attachments = veloce_core::Attachments::new(root.join("cache"));
    team.providers = Arc::new(move |_, _| Ok(Arc::new(shared.clone())));
    let store = team.open_store().unwrap();
    (team, script, store)
}

async fn say(handle: &mut Handle, text: &str) -> Vec<Event> {
    let command = Command::SendMessage {
        attachments: Vec::new(),
        text: text.into(),
        reasoning: None,
    };
    handle.commands.send(command).await.unwrap();
    let mut events = Vec::new();
    loop {
        let event = handle.events.recv().await.unwrap();
        let end = event.ends_turn();
        events.push(event);
        if end {
            return events;
        }
    }
}

#[tokio::test]
async fn a_turn_and_a_delegated_one_are_each_counted_once() {
    let (team, script, store) = team("ask", "tools=['ask']\n");
    let mut handle = Session::from_team(team.clone(), "a").unwrap().spawn();
    say(&mut handle, "hello").await;
    let rows = store.usage().unwrap();
    assert_eq!(rows.len(), 1);
    let first = &rows[0];
    assert_eq!((first.bot.as_str(), first.provider.as_str()), ("a", "s"));
    assert_eq!(
        (first.model.as_str(), first.purpose.as_str()),
        ("m", "reply")
    );
    assert_eq!(
        (
            first.input,
            first.output,
            first.cache_read,
            first.cache_write
        ),
        (100, 10, 40, 5)
    );
    assert!(first.conversation.is_some() && first.caller.is_none() && first.room.is_none());

    script
        .calls
        .lock()
        .unwrap()
        .push_back(("ask", json!({"bot": "b", "question": "?"})));
    let events = say(&mut handle, "ask b").await;
    let rows = store.usage().unwrap().split_off(1);
    let who: Vec<(&str, Option<&str>)> = rows
        .iter()
        .map(|r| (r.bot.as_str(), r.caller.as_deref()))
        .collect();
    assert_eq!(who, [("a", None), ("b", Some("a")), ("a", None)]);
    assert!(rows.iter().all(|r| r.turn == rows[0].turn));
    assert!(rows.iter().all(|r| r.conversation == rows[0].conversation));
    assert_ne!(rows[0].turn, store.usage().unwrap()[0].turn);
    // The end of the turn already adds up what `b` spent.
    let Some(Event::MessageEnd {
        usage,
        cost_usd,
        cost_partial,
        ..
    }) = events.last()
    else {
        panic!("{events:?}");
    };
    // No price is set here.
    assert_eq!((*cost_usd, *cost_partial), (None, false));
    assert_eq!(usage.input_tokens, 300);

    data::clean(&team.global, &store, &team.attachments).unwrap_err();
    drop(handle.commands);
    while handle.events.recv().await.is_some() {}
    data::clean(&team.global, &store, &team.attachments).unwrap();
    assert!(store.usage().unwrap().is_empty());
}

#[tokio::test]
async fn the_end_of_a_turn_costs_every_call_of_it() {
    // `b` has a price for its model, `a` only in the second case.
    for (test, a_priced) in [("cost", true), ("cost-partial", false)] {
        let (team, script, store) = team(test, "tools=['ask']\n");
        let price = |model: &str| {
            format!(
                "[prices.\"s/{model}\"]\ninput=1.0\noutput=1.0\ncache_read=1.0\ncache_write=1.0\n"
            )
        };
        let config = team.global.join("config.toml");
        let mut text = std::fs::read_to_string(&config).unwrap();
        text.push_str(&price("other"));
        if a_priced {
            text.push_str(&price("m"));
        }
        std::fs::write(&config, text).unwrap();
        let bot = team.global.join("bots/b.toml");
        let text = std::fs::read_to_string(&bot).unwrap();
        std::fs::write(&bot, text.replace("model='m'", "model='other'")).unwrap();
        let mut handle = Session::from_team(team, "a").unwrap().spawn();
        script
            .calls
            .lock()
            .unwrap()
            .push_back(("ask", json!({"bot": "b", "question": "?"})));
        let events = say(&mut handle, "ask b").await;
        let rows = store.usage().unwrap();
        let known: i64 = rows.iter().filter_map(|r| r.cost_microusd).sum();
        assert!(known > 0);
        let Some(Event::MessageEnd {
            cost_usd,
            cost_partial,
            ..
        }) = events.last()
        else {
            panic!("{events:?}");
        };
        assert_eq!(*cost_usd, Some(known as f64 / 1e6), "{rows:?}");
        assert_eq!(*cost_partial, !a_priced);
        // The next turn starts from zero.
        let events = say(&mut handle, "again").await;
        let last = store.usage().unwrap().pop().unwrap().cost_microusd;
        assert!(
            matches!(events.last(), Some(Event::MessageEnd { cost_usd, .. })
            if *cost_usd == last.map(|c| c as f64 / 1e6))
        );
    }
}

#[tokio::test]
async fn compaction_judge_and_reflection_are_counted() {
    let extra = "light_model='light'\njudge_model='judge'\npolicy='smart'\n\
                 tools=['shell','memory']\nreflect_every=1\ncontext_window=600\n";
    let (team, script, store) = team("purposes", extra);
    let mut handle = Session::from_team(team, "a").unwrap().spawn();
    say(&mut handle, &"filler ".repeat(300)).await;
    script
        .calls
        .lock()
        .unwrap()
        .push_back(("shell", json!({"command": "touch x"})));
    say(&mut handle, &"filler ".repeat(300)).await;
    let rows = store.usage().unwrap();
    for (purpose, model) in [
        ("reply", "m"),
        ("compact", "light"),
        ("judge", "judge"),
        ("reflect", "light"),
    ] {
        assert!(
            rows.iter()
                .any(|r| r.purpose == purpose && r.model == model),
            "{purpose}: {rows:?}"
        );
    }
}

#[tokio::test]
async fn a_room_names_its_rows() {
    let (team, _script, store) = team("room", "");
    let spec = RoomSpec {
        bots: vec!["a".into(), "b".into()],
        mode: RoomMode::Mention,
        lead: None,
    };
    let mut handle = Room::new(team, spec)
        .unwrap()
        .remember("dev")
        .unwrap()
        .spawn();
    handle
        .commands
        .send(Command::SendMessage {
            attachments: Vec::new(),
            text: "@a hi".into(),
            reasoning: None,
        })
        .await
        .unwrap();
    while !matches!(handle.events.recv().await.unwrap(), Event::Idle) {}
    let rows = store.usage().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].room.as_deref(), Some("dev"));
    assert!(rows[0].conversation.is_none());
}

/// A room turn, until the room is idle again.
async fn room_say(handle: &mut Handle, text: &str) -> Vec<Event> {
    handle
        .commands
        .send(Command::SendMessage {
            attachments: Vec::new(),
            text: text.into(),
            reasoning: None,
        })
        .await
        .unwrap();
    let mut events = Vec::new();
    loop {
        let event = handle.events.recv().await.unwrap();
        let idle = matches!(event, Event::Idle);
        events.push(event);
        if idle {
            return events;
        }
    }
}

#[tokio::test]
async fn a_room_ceiling_stops_its_billed_calls() {
    let (team, _script, store) = team("room-limit", "");
    // One dollar per million tokens: 110 millionths of a dollar per call.
    let config = team.global.join("config.toml");
    let mut text = std::fs::read_to_string(&config).unwrap();
    text.push_str("[prices.\"s/m\"]\ninput=1.0\noutput=1.0\ncache_read=1.0\ncache_write=1.0\n");
    std::fs::write(&config, text).unwrap();
    // A ceiling of 150: two calls (220) pass it, the third is refused.
    let limits = Limits {
        room_microusd: Some(BTreeMap::from([("dev".to_owned(), 150)])),
        ..Limits::default()
    };
    limits.save(&team.global).unwrap();
    let spec = RoomSpec {
        bots: vec!["a".into(), "b".into()],
        mode: RoomMode::Mention,
        lead: None,
    };
    let mut handle = Room::new(team.clone(), spec)
        .unwrap()
        .remember("dev")
        .unwrap()
        .spawn();
    for text in ["@a hi", "@a again"] {
        let events = room_say(&mut handle, text).await;
        assert!(
            events.iter().any(|e| matches!(e, Event::MessageEnd { .. })),
            "{text}: {events:?}"
        );
    }
    assert_eq!(store.usage().unwrap().len(), 2);
    // Past the ceiling, the call is refused before it starts, the room named.
    let events = room_say(&mut handle, "@a once more").await;
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Event::Error { message } if message.contains("dev"))),
        "{events:?}"
    );
    assert_eq!(store.usage().unwrap().len(), 2);
    // A chat of the same bot has no room: the ceiling does not apply to it.
    let mut chat = Session::from_team(team, "a").unwrap().spawn();
    let events = say(&mut chat, "hello").await;
    assert!(
        matches!(events.last(), Some(Event::MessageEnd { .. })),
        "{events:?}"
    );
}

#[tokio::test]
async fn a_failed_write_only_warns() {
    let (team, _script, _store) = team("broken", "");
    let mut handle = Session::from_team(team.clone(), "a").unwrap().spawn();
    rusqlite::Connection::open(team.global.join("veloce.db"))
        .unwrap()
        .execute_batch("DROP TABLE usage")
        .unwrap();
    let events = say(&mut handle, "hello").await;
    assert!(events.iter().any(|e| matches!(e, Event::Warning { .. })));
    assert!(matches!(events.last(), Some(Event::MessageEnd { .. })));
}

/// Answers every request with the model list of OpenCode.
async fn fake_models() -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let _ = socket.read(&mut [0; 4096]).await;
            let body = json!({"data": [{"id": "m", "cost": {"text": {
                "input": {"price": 3.0, "cache": {"read": 0.3}},
                "output": {"price": 15.0}
            }}}]})
            .to_string();
            let head = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\
                 connection: close\r\n\r\n",
                body.len()
            );
            let _ = socket.write_all((head + &body).as_bytes()).await;
        }
    });
    url
}

#[tokio::test]
async fn published_prices_are_fetched_in_the_background_and_applied() {
    let (team, _, store) = team("price", "");
    let url = fake_models().await;
    let config = format!("[providers.s]\nkind='opencode-zen'\nbase_url='{url}'\n");
    std::fs::write(team.global.join("config.toml"), config).unwrap();
    let cache = team.global.join("prices/s.json");
    let mut handle = Session::from_team(team.clone(), "a").unwrap().spawn();
    say(&mut handle, "hello").await;
    for _ in 0..500 {
        if cache.exists() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    say(&mut handle, "again").await;
    // The script reports cache writes, for which nothing is published.
    assert_eq!(store.usage().unwrap()[1].cost_microusd, None);

    let set = "[prices.\"s/m\"]\ninput=3\noutput=15\ncache_read=0.3\ncache_write=4\n";
    let config = format!("[providers.s]\nkind='mock'\n{set}");
    std::fs::write(team.global.join("config.toml"), config).unwrap();
    let mut handle = Session::from_team(team, "b").unwrap().spawn();
    say(&mut handle, "priced").await;
    // 55 × 3 + 10 × 15 + 40 × 0.3 + 5 × 4
    assert_eq!(store.usage().unwrap()[2].cost_microusd, Some(347));
}

#[tokio::test]
async fn a_failed_price_fetch_is_not_retried_by_bots_built_anew() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let asked = Arc::new(AtomicUsize::new(0));
    let count = asked.clone();
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            count.fetch_add(1, Ordering::SeqCst);
            let _ = socket.read(&mut [0; 4096]).await;
            let gone = "HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n";
            let _ = socket.write_all(gone.as_bytes()).await;
        }
    });
    let (team, script, _store) = team("retry", "tools=['ask']\n");
    let config = format!("[providers.s]\nkind='opencode-zen'\nbase_url='{url}'\n");
    std::fs::write(team.global.join("config.toml"), config).unwrap();
    let mut handle = Session::from_team(team, "a").unwrap().spawn();
    for _ in 0..2 {
        script
            .calls
            .lock()
            .unwrap()
            .push_back(("ask", json!({"bot": "b", "question": "?"})));
        say(&mut handle, "ask b").await;
        // Time for a fetch started during the turn to connect.
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    }
    assert_eq!(asked.load(Ordering::SeqCst), 1);
}

/// Sets the price of an input token of `s/m`, everything else being free.
fn price(team: &Team, input: u32) {
    let text = format!(
        "[providers.s]\nkind='mock'\n[prices.\"s/m\"]\ninput={input}\noutput=0\n\
         cache_read=0\ncache_write=0\n"
    );
    std::fs::write(team.global.join("config.toml"), text).unwrap();
}

#[tokio::test]
async fn an_open_session_takes_changed_prices_at_the_next_turn() {
    let (team, _, store) = team("reprice", "");
    let mut handle = Session::from_team(team.clone(), "a").unwrap().spawn();
    say(&mut handle, "unpriced").await;
    for input in [1, 2] {
        price(&team, input);
        say(&mut handle, "priced").await;
    }
    let costs: Vec<_> = store
        .usage()
        .unwrap()
        .iter()
        .map(|r| r.cost_microusd)
        .collect();
    assert_eq!(costs, [None, Some(55), Some(110)]);
}

#[tokio::test]
async fn an_open_room_takes_changed_prices_at_the_next_turn() {
    let (team, _, store) = team("reprice-room", "");
    let spec = RoomSpec {
        bots: vec!["a".into(), "b".into()],
        mode: RoomMode::Mention,
        lead: None,
    };
    let mut handle = Room::new(team.clone(), spec).unwrap().spawn();
    for input in [1, 2] {
        price(&team, input);
        let text = "@a hi".into();
        handle
            .commands
            .send(Command::SendMessage {
                attachments: Vec::new(),
                text,
                reasoning: None,
            })
            .await
            .unwrap();
        while !matches!(handle.events.recv().await.unwrap(), Event::Idle) {}
    }
    let costs: Vec<_> = store
        .usage()
        .unwrap()
        .iter()
        .map(|r| r.cost_microusd)
        .collect();
    assert_eq!(costs, [Some(55), Some(110)]);
}
