//! The files a call really changed: told live, and still there once the
//! conversation is read again.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use futures::stream;
use veloce_core::Team;
use veloce_core::hub::{Hub, Opened};
use veloce_proto::{ChangeKind, ContentPart, Event, Role, ToolCall};
use veloce_providers::{Chunk, ChunkStream, Provider, Request};

/// Bot `a` runs `sh <line>`, `bg <line>` (not waited for) or `ask` (bot `b`,
/// not waited for); `b` runs a slow command of its own.
#[derive(Default)]
struct Shell {
    calls: AtomicUsize,
}

impl Provider for Shell {
    fn stream(&self, request: Request) -> ChunkStream {
        let last = request.messages.last().unwrap();
        let text = last.plain_text();
        let done = last
            .content
            .iter()
            .any(|p| matches!(p, ContentPart::ToolResult { .. }));
        let call = |name: &str, arguments| {
            let id = format!("c{}", self.calls.fetch_add(1, Ordering::SeqCst));
            Chunk::ToolCall(ToolCall {
                id,
                name: name.into(),
                arguments,
            })
        };
        let shell = |line: &str| call("shell", serde_json::json!({"command": line}));
        let first = if done || last.role != Role::User {
            Chunk::Text("done".into())
        } else if let Some(line) = text.strip_prefix("sh ") {
            shell(line)
        } else if let Some(line) = text.strip_prefix("bg ") {
            call("shell", serde_json::json!({"command": line, "wait": false}))
        } else if text == "ask" {
            call(
                "ask",
                serde_json::json!({"bot": "b", "question": "go", "wait": false}),
            )
        } else if text.starts_with("a: ") {
            shell("sleep 1; echo late > late.txt")
        } else {
            Chunk::Text("ok".into())
        };
        Box::pin(stream::iter([
            Ok(first),
            Ok(Chunk::Done {
                usage: Default::default(),
                stop_reason: None,
            }),
        ]))
    }
}

struct Fixture {
    hub: Hub,
    home: PathBuf,
    folder: PathBuf,
}

fn open_hub(home: &Path, folder: &Path) -> Hub {
    let mut team = Team::new(home.to_owned(), None, Some(folder.to_owned()));
    let provider = Arc::new(Shell::default());
    team.attachments = veloce_core::Attachments::new(home.join("cache"));
    team.providers = Arc::new(move |_, _| Ok(provider.clone()));
    team.open_store().unwrap();
    Hub::new(team)
}

fn fixture(test: &str, policy: &str) -> Fixture {
    let root = std::env::temp_dir().join(format!("veloce-changed-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let home = root.join("home");
    std::fs::create_dir_all(home.join("bots")).unwrap();
    std::fs::create_dir_all(root.join("ws")).unwrap();
    std::fs::write(home.join("config.toml"), "[providers.s]\nkind='mock'\n").unwrap();
    for bot in ["a", "b"] {
        let body = format!(
            "name='{bot}'\nprovider='s'\nmodel='m'\ntools=['shell','ask']\npolicy='{policy}'\n"
        );
        std::fs::write(home.join(format!("bots/{bot}.toml")), body).unwrap();
    }
    let folder = root.join("ws").canonicalize().unwrap();
    std::fs::write(folder.join("a.txt"), "one\n").unwrap();
    Fixture {
        hub: open_hub(&home, &folder),
        home,
        folder,
    }
}

/// `path kind` of every change told in these events, however deep.
fn told<'a>(events: impl IntoIterator<Item = &'a Event>) -> Vec<String> {
    let mut out = Vec::new();
    for mut event in events {
        while let Event::Delegated { event: inner, .. } = event {
            event = inner;
        }
        if let Event::FilesChanged { files, .. } = event {
            out.extend(files.iter().map(|f| format!("{} {:?}", f.path, f.kind)));
        }
    }
    out
}

fn kept(opened: &Opened) -> Vec<String> {
    told(opened.notes.iter().map(|n| &n.event))
}

impl Fixture {
    fn create(&self) -> i64 {
        let folder = self.folder.to_str().unwrap();
        self.hub.create("a", Some(folder)).unwrap().id
    }

    /// Sends `text` and reads the turn to its end; `stop`: cancels it as soon
    /// as the file of that name appears.
    async fn turn(&self, id: i64, text: &str, stop: Option<&str>) -> Vec<Event> {
        let mut window = self.hub.open(id).unwrap();
        self.hub.send(id, text.into(), None).await.unwrap();
        if let Some(file) = stop {
            while !self.folder.join(file).exists() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            self.hub.cancel(id).await.unwrap();
        }
        let mut events = Vec::new();
        loop {
            let event = tokio::time::timeout(Duration::from_secs(20), window.events.recv())
                .await
                .expect("the turn does not end")
                .unwrap();
            let over = event.ends_turn();
            events.push(event);
            if over {
                return events;
            }
        }
    }
}

#[tokio::test]
async fn a_command_s_changes_are_told_and_read_again_after_a_reopening() {
    let f = fixture("sed", "yolo");
    let id = f.create();
    let events = f.turn(id, "sh sed -i s/one/two/ a.txt", None).await;
    assert_eq!(told(&events), ["a.txt Modified"]);
    let change = events.iter().find_map(|e| match e {
        Event::FilesChanged { files, shared, .. } => Some((files[0].clone(), *shared)),
        _ => None,
    });
    let (file, shared) = change.unwrap();
    assert_eq!(
        (file.kind, file.added, file.removed),
        (ChangeKind::Modified, 1, 1)
    );
    assert!(!shared);
    // Before the result of its call.
    let at = |wanted: fn(&Event) -> bool| events.iter().position(wanted).unwrap();
    assert!(
        at(|e| matches!(e, Event::FilesChanged { .. }))
            < at(|e| matches!(e, Event::ToolResult { .. }))
    );
    // A failed command still changed what it changed; one that changed nothing says nothing.
    let events = f.turn(id, "sh echo x > made; exit 3", None).await;
    assert_eq!(told(&events), ["made Created"]);
    let events = f.turn(id, "sh true", None).await;
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, Event::FilesChanged { .. }))
    );

    drop(f.hub);
    let again = open_hub(&f.home, &f.folder);
    // The first hub lets go of the conversation on its own.
    let opened = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            match again.open(id) {
                Ok(opened) => return opened,
                Err(_) => tokio::time::sleep(Duration::from_millis(10)).await,
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(kept(&opened), ["a.txt Modified", "made Created"]);
}

#[tokio::test]
async fn a_stopped_command_tells_what_it_had_changed() {
    let f = fixture("stop", "yolo");
    let id = f.create();
    let events = f
        .turn(id, "sh echo x > started; sleep 30", Some("started"))
        .await;
    assert!(matches!(events.last(), Some(Event::Cancelled { .. })));
    assert_eq!(told(&events), ["started Created"]);
    assert_eq!(kept(&f.hub.open(id).unwrap()), ["started Created"]);
}

#[tokio::test]
async fn a_command_not_waited_for_tells_its_changes_at_its_end() {
    let f = fixture("bg", "yolo");
    let id = f.create();
    let events = f.turn(id, "bg sleep 0.3; echo x > behind", None).await;
    assert_eq!(told(&events), ["behind Created"]);
    assert_eq!(kept(&f.hub.open(id).unwrap()), ["behind Created"]);
}

#[tokio::test]
async fn a_refused_command_tells_nothing() {
    let f = fixture("refused", "strict");
    let id = f.create();
    let mut window = f.hub.open(id).unwrap();
    f.hub
        .send(id, "sh echo x > never".into(), None)
        .await
        .unwrap();
    loop {
        let event = window.events.recv().await.unwrap();
        assert!(!matches!(event, Event::FilesChanged { .. }));
        if let Event::PermissionAsked { call_id, .. } = &event {
            f.hub.answer(id, call_id.clone(), false).await.unwrap();
        }
        if event.ends_turn() {
            break;
        }
    }
    assert!(!f.folder.join("never").exists());
}

#[tokio::test]
async fn a_bot_still_working_after_the_turn_leaves_its_changes_in_the_traces() {
    let f = fixture("later", "yolo");
    let id = f.create();
    f.turn(id, "ask", None).await;
    let found = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let opened = f.hub.open(id).unwrap();
            let events = opened.traces.iter().flat_map(|t| &t.events);
            let found = told(events);
            if !found.is_empty() {
                return found;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("nothing kept");
    assert_eq!(found, ["late.txt Created"]);
}
