//! `show_image`: what is accepted, what the model gets, what the history keeps.

use std::path::PathBuf;
use std::sync::Arc;

use serde_json::json;
use veloce_core::{Handle, Session, Team};
use veloce_proto::{Command, ContentPart, Event};
use veloce_providers::{MockProvider, Request};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n0000";

struct Setup {
    team: Team,
    mock: Arc<MockProvider>,
    work: PathBuf,
    outside: PathBuf,
}

fn setup(test: &str, tools: &str) -> Setup {
    let root = std::env::temp_dir().join(format!("veloce-img-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let home = root.join("home");
    std::fs::create_dir_all(home.join("bots")).unwrap();
    std::fs::create_dir_all(root.join("ws")).unwrap();
    std::fs::create_dir_all(root.join("out")).unwrap();
    std::fs::write(home.join("config.toml"), "[providers.s]\nkind='mock'\n").unwrap();
    let spec = format!("name='a'\nprovider='s'\nmodel='m'\n{tools}");
    std::fs::write(home.join("bots/a.toml"), spec).unwrap();
    let mock = Arc::new(MockProvider::default());
    let shared = mock.clone();
    let work = root.join("ws").canonicalize().unwrap();
    let mut team = Team::new(home.clone(), None, Some(work.clone()));
    team.attachments = veloce_core::Attachments::new(home.join("cache"));
    team.providers = Arc::new(move |_, _| Ok(shared.clone()));
    team.open_store().unwrap();
    Setup {
        team,
        mock,
        work,
        outside: root.join("out").canonicalize().unwrap(),
    }
}

fn open(s: &Setup) -> Handle {
    Session::from_team(s.team.clone(), "a").unwrap().spawn()
}

/// What the tool answers to `!call show_image <args>`: the events of the turn.
async fn show(handle: &mut Handle, args: serde_json::Value) -> Vec<Event> {
    call(handle, "show_image", args).await
}

async fn call(handle: &mut Handle, tool: &str, args: serde_json::Value) -> Vec<Event> {
    let text = format!("!call {tool} {args}");
    let command = Command::SendMessage {
        attachments: Vec::new(),
        text,
        reasoning: None,
    };
    handle.commands.send(command).await.unwrap();
    let mut events = Vec::new();
    loop {
        let event = handle.events.recv().await.unwrap();
        let end = event.ends_turn();
        let asked = matches!(event, Event::PermissionAsked { .. });
        events.push(event);
        if end || asked {
            return events;
        }
    }
}

fn result(events: &[Event]) -> (bool, String) {
    events
        .iter()
        .find_map(|e| match e {
            Event::ToolResult {
                content, is_error, ..
            } => Some((*is_error, content.clone())),
            _ => None,
        })
        .expect("a result")
}

fn asked(events: &[Event]) -> bool {
    events
        .iter()
        .any(|e| matches!(e, Event::PermissionAsked { .. }))
}

const READ: &str = "tools=['read']\n";

#[tokio::test]
async fn a_png_is_shown_with_a_line_of_text_and_its_id_stays_in_the_history() {
    let s = setup("png", READ);
    std::fs::write(s.work.join("shot.png"), PNG).unwrap();
    let events = show(
        &mut open(&s),
        json!({"path": "shot.png", "caption": "the shot"}),
    )
    .await;
    let (error, content) = result(&events);
    assert!(!error, "{content}");
    assert!(
        content.starts_with("Shown to the user: shot.png"),
        "{content}"
    );
    let id = content
        .split("(image ")
        .nth(1)
        .unwrap()
        .trim_end_matches(')');
    assert_eq!(id.len(), 64);
    // Kept in the cache of the attachments, as an upload of the human is.
    let (attachment, _) = s.team.attachments.get(id).expect("in the cache");
    assert_eq!(attachment.media_type, "image/png");
    // The next request carries it in the history, and nothing but text.
    let requests: Vec<Request> = s.mock.requests();
    let history = &requests[1].messages;
    let kept = history
        .iter()
        .flat_map(|m| &m.content)
        .any(|p| matches!(p, ContentPart::ToolResult { content, .. } if content.contains(id)));
    assert!(kept);
    assert!(
        !history
            .iter()
            .flat_map(|m| &m.content)
            .any(|p| matches!(p, ContentPart::Image { .. }))
    );
}

#[tokio::test]
async fn the_type_comes_from_the_bytes_and_svg_is_refused() {
    let s = setup("types", READ);
    let mut handle = open(&s);
    for (name, bytes, ok) in [
        ("a.txt", &b"\xff\xd8\xff\xe0jpeg"[..], true),
        ("b.png", b"GIF89a0000", true),
        ("c.bin", b"RIFF0000WEBPVP8 ", true),
        ("fake.png", b"just some text, not a png", false),
        (
            "d.svg",
            b"<svg xmlns='http://www.w3.org/2000/svg'><script>x()</script></svg>",
            false,
        ),
        ("e.png", b"<svg xmlns='http://www.w3.org/2000/svg'/>", false),
        ("empty.png", b"", false),
    ] {
        std::fs::write(s.work.join(name), bytes).unwrap();
        let (error, content) = result(&show(&mut handle, json!({"path": name})).await);
        assert_eq!(!error, ok, "{name}: {content}");
        if !ok {
            assert!(content.contains("not an image"), "{content}");
        }
    }
}

#[tokio::test]
async fn ten_megabytes_at_most() {
    let s = setup("size", READ);
    let mut handle = open(&s);
    let mut big = PNG.to_vec();
    big.resize(10 * 1024 * 1024, 0);
    std::fs::write(s.work.join("ok.png"), &big).unwrap();
    assert!(!result(&show(&mut handle, json!({"path": "ok.png"})).await).0);
    big.push(0);
    std::fs::write(s.work.join("big.png"), &big).unwrap();
    let (error, content) = result(&show(&mut handle, json!({"path": "big.png"})).await);
    assert!(error && content.contains("too large"), "{content}");
}

#[tokio::test]
async fn a_path_outside_the_rights_of_read_is_not_shown_without_asking() {
    let s = setup("outside", READ);
    std::fs::write(s.outside.join("o.png"), PNG).unwrap();
    let absolute = s.outside.join("o.png");
    let events = show(&mut open(&s), json!({"path": absolute})).await;
    assert!(asked(&events), "outside the project, as `read`");
    let events = show(
        &mut open(&setup("outside2", READ)),
        json!({"path": "../out/o.png"}),
    )
    .await;
    assert!(asked(&events));
}

#[cfg(unix)]
#[tokio::test]
async fn a_link_to_the_outside_is_judged_by_where_it_leads() {
    let s = setup("link", READ);
    std::fs::write(s.outside.join("o.png"), PNG).unwrap();
    std::os::unix::fs::symlink(s.outside.join("o.png"), s.work.join("link.png")).unwrap();
    assert!(asked(
        &show(&mut open(&s), json!({"path": "link.png"})).await
    ));
    // Nothing is stored before the answer.
    assert!(!s.work.join("../home/cache").exists());
}

#[tokio::test]
async fn a_secret_is_denied_like_read_does() {
    let s = setup("secret", READ);
    std::fs::write(s.work.join(".env"), PNG).unwrap();
    let (error, content) = result(&show(&mut open(&s), json!({"path": ".env"})).await);
    assert!(error && content.contains("refused by policy"), "{content}");
}

#[tokio::test]
async fn only_a_bot_that_can_read_gets_the_tool() {
    for (tools, offered) in [(READ, true), ("tools=['glob']\n", false), ("", false)] {
        let s = setup("offer", tools);
        let mut handle = Session::from_team(s.team.clone(), "a").unwrap().spawn();
        let command = Command::SendMessage {
            attachments: Vec::new(),
            text: "hi".into(),
            reasoning: None,
        };
        handle.commands.send(command).await.unwrap();
        while !handle.events.recv().await.unwrap().ends_turn() {}
        let tools: Vec<String> = s.mock.requests()[0]
            .tools
            .iter()
            .map(|t| t.name.clone())
            .collect();
        assert_eq!(
            tools.contains(&"show_image".to_owned()),
            offered,
            "{tools:?}"
        );
    }
}

#[tokio::test]
async fn show_html_takes_a_path_or_content_and_marks_an_artifact() {
    let s = setup("html", READ);
    let mut handle = open(&s);
    std::fs::write(s.work.join("page.html"), "<h1>é</h1>").unwrap();

    let events = call(
        &mut handle,
        "show_html",
        json!({"name": "Page", "path": "page.html"}),
    )
    .await;
    let (error, content) = result(&events);
    assert!(!error, "{content}");
    assert!(
        content.starts_with("Shown to the user: Page (artifact "),
        "{content}"
    );
    let id = content
        .split("(artifact ")
        .nth(1)
        .unwrap()
        .trim_end_matches(')');
    let (attachment, path) = s.team.attachments.artifact(id).expect("an artifact");
    assert_eq!(attachment.name, "Page");
    assert_eq!(std::fs::read_to_string(path).unwrap(), "<h1>é</h1>");

    let events = call(
        &mut handle,
        "show_html",
        json!({"name": "Inline", "content": "<p>x</p>"}),
    )
    .await;
    let (error, content) = result(&events);
    assert!(!error && content.contains("(artifact "), "{content}");
    let id = content
        .split("(artifact ")
        .nth(1)
        .unwrap()
        .trim_end_matches(')');
    assert!(s.team.attachments.artifact(id).is_some());
    // A real attachment is not an artifact.
    let image = {
        let mut upload = s.team.attachments.upload(1024).unwrap();
        upload.write(b"<p>x</p>").unwrap();
        upload.finish("a.html").unwrap()
    };
    assert!(s.team.attachments.get(&image.id).is_some());
    assert!(s.team.attachments.artifact(&image.id).is_none() || image.id == id);
}

#[tokio::test]
async fn show_html_wants_exactly_one_of_path_and_content() {
    let s = setup("html-args", READ);
    let mut handle = open(&s);
    std::fs::write(s.work.join("page.html"), "<p>").unwrap();
    for args in [
        json!({"name": "x"}),
        json!({"name": "x", "path": "page.html", "content": "<p>"}),
        json!({"path": "page.html"}),
        json!({"name": "  ", "content": "<p>"}),
    ] {
        let events = call(&mut handle, "show_html", args.clone()).await;
        let (error, content) = result(&events);
        assert!(error, "{args}: {content}");
    }
}

#[tokio::test]
async fn show_html_refuses_more_than_2_mb_and_what_is_not_utf8() {
    let s = setup("html-limits", READ);
    let mut handle = open(&s);
    let big = "a".repeat(2 * 1024 * 1024 + 1);
    let ok = "a".repeat(2 * 1024 * 1024);
    std::fs::write(s.work.join("big.html"), &big).unwrap();
    std::fs::write(s.work.join("bad.html"), b"<p>\xff\xfe</p>").unwrap();
    for args in [
        json!({"name": "big", "path": "big.html"}),
        json!({"name": "big", "content": big}),
        json!({"name": "bad", "path": "bad.html"}),
    ] {
        let events = call(&mut handle, "show_html", args).await;
        let (error, content) = result(&events);
        assert!(error, "{content}");
        assert!(
            content.contains("too large") || content.contains("UTF-8"),
            "{content}"
        );
    }
    let events = call(
        &mut handle,
        "show_html",
        json!({"name": "ok", "content": ok}),
    )
    .await;
    assert!(!result(&events).0);
}

#[tokio::test]
async fn show_html_path_follows_the_rules_of_read() {
    let s = setup("html-read", READ);
    let mut handle = open(&s);
    std::fs::write(s.outside.join("o.html"), "<p>").unwrap();
    let path = s.outside.join("o.html").display().to_string();
    let events = call(&mut handle, "show_html", json!({"name": "o", "path": path})).await;
    assert!(asked(&events) || result_is_error(&events));
}

fn result_is_error(events: &[Event]) -> bool {
    events
        .iter()
        .any(|e| matches!(e, Event::ToolResult { is_error: true, .. }))
}
