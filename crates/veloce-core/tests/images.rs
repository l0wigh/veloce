//! `show_image`: what is accepted, what the model gets, what the history keeps.

use std::path::PathBuf;
use std::sync::Arc;

use serde_json::json;
use veloce_core::{Handle, Session, Team};
use veloce_proto::{Command, ContentPart, Event};
use veloce_providers::{MockProvider, Request};

/// A chunk of a PNG. The checksum is not read by anyone here.
fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = (data.len() as u32).to_be_bytes().to_vec();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    out.extend_from_slice(&[0; 4]);
    out
}

/// A PNG made of `chunks` between the header and the end.
fn png_with(chunks: &[Vec<u8>]) -> Vec<u8> {
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    out.extend(chunk(b"IHDR", &[0; 13]));
    for c in chunks {
        out.extend_from_slice(c);
    }
    out.extend(chunk(b"IEND", &[]));
    out
}

fn png() -> Vec<u8> {
    png_with(&[chunk(b"IDAT", b"pixels")])
}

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
    std::fs::write(s.work.join("shot.png"), png()).unwrap();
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
    let jpeg = jpeg_with(&[]);
    let gif = b"GIF89a\x01\0\x01\0\0\0\0\x2C\0\0\0\0\x01\0\x01\0\0\x02\0\x3B";
    let webp = riff(&[web_chunk(b"VP8L", b"data")]);
    for (name, bytes, ok) in [
        ("a.txt", &jpeg[..], true),
        ("b.png", &gif[..], true),
        ("c.bin", &webp[..], true),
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
    let mut big = png();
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
    std::fs::write(s.outside.join("o.png"), png()).unwrap();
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
    std::fs::write(s.outside.join("o.png"), png()).unwrap();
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
    std::fs::write(s.work.join(".env"), png()).unwrap();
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

// ---- shown without metadata ----

/// What `show_image` keeps of the file `name` holding `bytes`: the cached copy.
async fn kept(test: &str, name: &str, bytes: &[u8]) -> Result<Vec<u8>, String> {
    let s = setup(test, READ);
    std::fs::write(s.work.join(name), bytes).unwrap();
    let events = show(&mut open(&s), json!({"path": name})).await;
    let (error, content) = result(&events);
    if error {
        return Err(content);
    }
    let id = content
        .split("(image ")
        .nth(1)
        .unwrap()
        .trim_end_matches(')');
    let (_, path) = s.team.attachments.get(id).expect("in the cache");
    Ok(std::fs::read(path).unwrap())
}

fn segment(marker: u8, data: &[u8]) -> Vec<u8> {
    let mut out = vec![0xFF, marker];
    out.extend_from_slice(&((data.len() + 2) as u16).to_be_bytes());
    out.extend_from_slice(data);
    out
}

/// A JPEG: `before` between the start and the scan, then the scan.
fn jpeg_with(before: &[Vec<u8>]) -> Vec<u8> {
    let mut out = vec![0xFF, 0xD8];
    out.extend(segment(0xE0, b"JFIF\0"));
    for s in before {
        out.extend_from_slice(s);
    }
    out.extend(segment(0xDA, &[1, 1, 0, 0, 63, 0]));
    // Entropy-coded data: stuffed 0xFF 0x00, a restart marker.
    out.extend_from_slice(&[0x12, 0xFF, 0x00, 0x34, 0xFF, 0xD0, 0x56]);
    out.extend_from_slice(&[0xFF, 0xD9]);
    out
}

#[tokio::test]
async fn a_png_loses_its_text_and_exif_chunks_and_keeps_the_pixels() {
    let with = png_with(&[
        chunk(b"tEXt", b"GPS\0here"),
        chunk(b"eXIf", b"MM\0*"),
        chunk(b"IDAT", b"pixels"),
        chunk(b"zTXt", b"k\0\0zz"),
        chunk(b"iTXt", b"XML:com.adobe.xmp\0"),
    ]);
    let out = kept("png-meta", "a.png", &with).await.unwrap();
    assert_eq!(out, png());
    // Data after the end is not kept either.
    let mut tail = png();
    tail.extend_from_slice(b"secret");
    assert_eq!(kept("png-tail", "b.png", &tail).await.unwrap(), png());
}

#[tokio::test]
async fn a_jpeg_loses_its_app1_segments_and_keeps_the_scan() {
    let exif = segment(0xE1, b"Exif\0\0MM\0*gps");
    let xmp = segment(0xE1, b"http://ns.adobe.com/xap/1.0/\0<x/>");
    let table = segment(0xDB, &[0; 65]);
    let with = jpeg_with(&[exif, table.clone(), xmp]);
    let out = kept("jpeg-meta", "a.jpg", &with).await.unwrap();
    assert_eq!(out, jpeg_with(&[table]));
    assert!(!out.windows(4).any(|w| w == b"Exif"));
}

fn riff(chunks: &[Vec<u8>]) -> Vec<u8> {
    let body: Vec<u8> = chunks.concat();
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&((body.len() + 4) as u32).to_le_bytes());
    out.extend_from_slice(b"WEBP");
    out.extend(body);
    out
}

/// A chunk of a WebP, padded to an even size.
fn web_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = kind.to_vec();
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(data);
    if data.len() % 2 == 1 {
        out.push(0);
    }
    out
}

#[tokio::test]
async fn a_webp_loses_exif_and_xmp_and_its_flags_and_size_follow() {
    let mut flags = vec![0x1C, 0, 0, 0];
    flags.extend_from_slice(&[0; 6]);
    let with = riff(&[
        web_chunk(b"VP8X", &flags),
        web_chunk(b"VP8L", b"odd"),
        web_chunk(b"EXIF", b"Exif\0\0MM"),
        web_chunk(b"XMP ", b"<x:xmpmeta/>"),
    ]);
    flags[0] = 0x10;
    let expected = riff(&[web_chunk(b"VP8X", &flags), web_chunk(b"VP8L", b"odd")]);
    let out = kept("webp-meta", "a.webp", &with).await.unwrap();
    assert_eq!(out, expected);
    let size = u32::from_le_bytes(out[4..8].try_into().unwrap()) as usize;
    assert_eq!(size + 8, out.len());
}

#[tokio::test]
async fn a_gif_is_kept_as_it_is() {
    let mut gif = b"GIF89a".to_vec();
    gif.extend_from_slice(&[
        1, 0, 1, 0, 0, 0, 0, 0x2C, 0, 0, 0, 0, 1, 0, 1, 0, 0, 2, 0, 0x3B,
    ]);
    assert_eq!(kept("gif", "a.gif", &gif).await.unwrap(), gif);
}

#[tokio::test]
async fn an_image_cut_short_or_badly_made_is_refused_for_every_format() {
    let png = png_with(&[chunk(b"tEXt", b"k\0v"), chunk(b"IDAT", b"pixels")]);
    let jpeg = jpeg_with(&[segment(0xE1, b"Exif\0\0")]);
    let webp = riff(&[web_chunk(b"VP8L", b"data"), web_chunk(b"EXIF", b"Exif")]);
    let mut gif = b"GIF89a".to_vec();
    gif.extend_from_slice(&[
        1, 0, 1, 0, 0, 0, 0, 0x2C, 0, 0, 0, 0, 1, 0, 1, 0, 0, 2, 0, 0x3B,
    ]);
    for (name, bytes, cut) in [
        ("png", &png, png.len() - 5),
        ("png", &png, 30),
        ("jpg", &jpeg, jpeg.len() - 2),
        ("jpg", &jpeg, 12),
        ("webp", &webp, webp.len() - 4),
        ("gif", &gif, gif.len() - 1),
    ] {
        let err = kept(
            &format!("cut-{name}-{cut}"),
            &format!("c.{name}"),
            &bytes[..cut],
        )
        .await
        .expect_err(&format!("{name} cut at {cut} is refused"));
        assert!(err.contains("malformed"), "{err}");
    }
    // A header and nothing after it.
    assert!(
        kept("only-head", "d.png", b"\x89PNG\r\n\x1a\n0000")
            .await
            .is_err()
    );
}

#[tokio::test]
async fn send_file_copies_any_file_and_the_model_gets_one_line() {
    let s = setup("send", READ);
    std::fs::write(s.work.join("report.bin"), [0u8, 159, 146, 150]).unwrap();
    let events = call(
        &mut open(&s),
        "send_file",
        json!({"path": "report.bin", "caption": "the report"}),
    )
    .await;
    let (error, content) = result(&events);
    assert!(!error, "{content}");
    assert!(
        content.starts_with("Sent to the user: report.bin (file "),
        "{content}"
    );
    let id = content
        .split("(file ")
        .nth(1)
        .unwrap()
        .trim_end_matches(')');
    let (attachment, path) = s.team.attachments.get(id).expect("in the cache");
    assert_eq!(attachment.media_type, "application/octet-stream");
    assert_eq!(std::fs::read(path).unwrap(), [0u8, 159, 146, 150]);
}

#[tokio::test]
async fn send_file_refuses_a_folder() {
    let s = setup("send-dir", READ);
    std::fs::create_dir(s.work.join("sub")).unwrap();
    let (error, content) = result(&call(&mut open(&s), "send_file", json!({"path": "sub"})).await);
    assert!(
        error && content.contains("not a file; make an archive"),
        "{content}"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn send_file_follows_the_rules_of_read_for_links_and_secrets() {
    let s = setup("send-link", READ);
    std::fs::write(s.outside.join("o.txt"), "x").unwrap();
    std::os::unix::fs::symlink(s.outside.join("o.txt"), s.work.join("link.txt")).unwrap();
    let events = call(&mut open(&s), "send_file", json!({"path": "link.txt"})).await;
    assert!(asked(&events));
    assert!(!s.work.join("../home/cache").exists());
    let s = setup("send-secret", READ);
    std::fs::write(s.work.join(".env"), "KEY=1").unwrap();
    let events = call(&mut open(&s), "send_file", json!({"path": ".env"})).await;
    let (error, content) = result(&events);
    assert!(error && content.contains("refused by policy"), "{content}");
}

#[tokio::test]
async fn send_file_is_offered_with_show_image_and_after_show_html() {
    let s = setup("send-offer", READ);
    let mut handle = open(&s);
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
    let at = |n: &str| tools.iter().position(|t| t == n).unwrap();
    assert!(at("send_file") > at("show_html"), "{tools:?}");
}
