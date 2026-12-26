//! What `serve` asks of the hub: titles, reasoning levels, states and undo.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::stream;
use tokio::sync::broadcast;
use veloce_core::Team;
use veloce_core::hub::Hub;
use veloce_proto::{
    Activity, ContentPart, ConversationState, CronSpec, Effort, Event, Overlap, Role, ToolCall,
};
use veloce_providers::{Chunk, ChunkStream, Provider, Request};

/// Writes `new.txt` when asked to `write`, else just answers. Keeps the
/// reasoning level and the model of every request.
#[derive(Default)]
struct Writer {
    levels: Mutex<Vec<Option<Effort>>>,
    models: Mutex<Vec<String>>,
}

impl Provider for Writer {
    fn stream(&self, request: Request) -> ChunkStream {
        self.levels.lock().unwrap().push(request.reasoning);
        self.models.lock().unwrap().push(request.model.clone());
        let last = request.messages.last().unwrap();
        let first = if last.role == Role::User && last.plain_text() == "write" {
            Chunk::ToolCall(ToolCall {
                id: "1".into(),
                name: "write".into(),
                arguments: serde_json::json!({"path": "new.txt", "content": "x"}),
            })
        } else {
            let done = last
                .content
                .iter()
                .any(|p| matches!(p, ContentPart::ToolResult { .. }));
            Chunk::Text(if done { "written" } else { "hello\nthere" }.into())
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

/// A hub with a bot `a` that must ask before writing.
fn hub(test: &str) -> (Hub, Arc<Writer>, std::path::PathBuf) {
    let root = std::env::temp_dir().join(format!("veloce-hub-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let home = root.join("home");
    std::fs::create_dir_all(home.join("bots")).unwrap();
    std::fs::create_dir_all(root.join("ws")).unwrap();
    std::fs::write(home.join("config.toml"), "[providers.s]\nkind='mock'\n").unwrap();
    std::fs::write(
        home.join("bots/a.toml"),
        "name='a'\nprovider='s'\nmodel='m'\ntools=['write']\npolicy='strict'\nreasoning='low'\n",
    )
    .unwrap();
    let folder = root.join("ws").canonicalize().unwrap();
    let mut team = Team::new(home, None, Some(folder.clone()));
    let writer = Arc::new(Writer::default());
    let provider = writer.clone();
    team.attachments = veloce_core::Attachments::new(root.join("cache"));
    team.providers = Arc::new(move |_, _| Ok(provider.clone()));
    team.open_store().unwrap();
    (Hub::new(team), writer, folder)
}

async fn next(changes: &mut broadcast::Receiver<Activity>) -> ConversationState {
    tokio::time::timeout(Duration::from_secs(5), changes.recv())
        .await
        .expect("no change in time")
        .unwrap()
        .state
}

#[tokio::test]
async fn states_follow_a_turn_which_can_then_be_undone() {
    let (hub, _, folder) = hub("states");
    let id = hub.create("a", Some(folder.to_str().unwrap())).unwrap().id;
    let other = hub.create("a", Some(folder.to_str().unwrap())).unwrap().id;
    assert_eq!(hub.conversation(id).unwrap().state, None);
    assert!(hub.activity().is_empty());
    let mut changes = hub.watch();

    let mut window = hub.open(id).unwrap();
    assert_eq!(window.conversation.state, Some(ConversationState::Idle));
    hub.send(id, "write".into(), None).await.unwrap();
    assert_eq!(next(&mut changes).await, ConversationState::Running);
    assert_eq!(next(&mut changes).await, ConversationState::Permission);
    let waiting = hub.conversation(id).unwrap();
    assert_eq!(waiting.state, Some(ConversationState::Permission));
    // Refused from any conversation of the folder.
    assert!(hub.undo(other).is_err());

    assert!(hub.answer(id, "1".into(), true).await.unwrap());
    assert_eq!(next(&mut changes).await, ConversationState::Running);
    assert_eq!(next(&mut changes).await, ConversationState::Idle);
    while !window.events.recv().await.unwrap().ends_turn() {}
    let done = hub.conversation(id).unwrap();
    assert_eq!(done.preview.as_deref(), Some("written"));
    assert!(done.updated_at.is_some_and(|t| t > 0));

    assert!(folder.join("new.txt").exists());
    let undone = hub.undo(id).unwrap();
    assert_eq!(undone.restored.len(), 1);
    assert!(!folder.join("new.txt").exists());
    assert!(hub.undo(id).unwrap().restored.is_empty());
}

/// Sends `write` and allows it; returns the id of the request.
async fn write(hub: &Hub, id: i64) -> String {
    let mut window = hub.open(id).unwrap();
    hub.send(id, "write".into(), None).await.unwrap();
    let mut asked = String::new();
    loop {
        match window.events.recv().await.unwrap() {
            Event::PermissionAsked { call_id, .. } => {
                asked = call_id.clone();
                assert!(hub.answer(id, call_id, true).await.unwrap());
            }
            event if event.ends_turn() => return asked,
            _ => {}
        }
    }
}

/// The provider numbers its calls alike each time.
#[tokio::test]
async fn a_late_answer_never_fits_a_later_request() {
    let (hub, _, folder) = hub("ids");
    let id = hub.create("a", Some(folder.to_str().unwrap())).unwrap().id;
    let first = write(&hub, id).await;
    std::fs::remove_file(folder.join("new.txt")).unwrap();
    let mut window = hub.open(id).unwrap();
    hub.send(id, "write".into(), None).await.unwrap();
    let second = loop {
        if let Event::PermissionAsked { call_id, .. } = window.events.recv().await.unwrap() {
            break call_id;
        }
    };
    assert_ne!(first, second);
    // A window that still shows the first request allows nothing.
    assert!(!hub.answer(id, first, true).await.unwrap());
    assert!(!folder.join("new.txt").exists());
}

#[tokio::test]
async fn undo_leaves_the_work_of_the_other_conversations() {
    let (hub, _, folder) = hub("scoped");
    let mine = hub.create("a", Some(folder.to_str().unwrap())).unwrap().id;
    let other = hub.create("a", Some(folder.to_str().unwrap())).unwrap().id;
    write(&hub, other).await;
    assert!(hub.undo(mine).unwrap().restored.is_empty());
    assert!(folder.join("new.txt").exists());
    assert_eq!(hub.undo(other).unwrap().restored.len(), 1);
    assert!(!folder.join("new.txt").exists());
}

#[tokio::test]
async fn closing_a_working_conversation_makes_it_idle() {
    let (hub, _, folder) = hub("closed");
    let id = hub.create("a", Some(folder.to_str().unwrap())).unwrap().id;
    let mut changes = hub.watch();
    // Two messages queued: still running between their turns.
    hub.send(id, "write".into(), None).await.unwrap();
    hub.send(id, "hi".into(), None).await.unwrap();
    assert_eq!(next(&mut changes).await, ConversationState::Running);
    assert_eq!(next(&mut changes).await, ConversationState::Permission);
    hub.delete_conversation(id).await.unwrap();
    assert_eq!(next(&mut changes).await, ConversationState::Idle);
    assert!(hub.activity().is_empty());
}

#[tokio::test]
async fn the_level_of_a_turn_is_the_message_else_the_conversation_else_the_bot() {
    let (hub, writer, folder) = hub("reasoning");
    let id = hub.create("a", Some(folder.to_str().unwrap())).unwrap().id;
    let mut window = hub.open(id).unwrap();
    let mut turn = async |level: Option<Effort>| {
        hub.send(id, "hi".into(), level).await.unwrap();
        while !window.events.recv().await.unwrap().ends_turn() {}
        writer.levels.lock().unwrap().pop().unwrap()
    };
    assert_eq!(turn(None).await, Some(Effort::Low));
    let set = hub.set_reasoning(id, Some(Effort::High)).unwrap();
    assert_eq!(set.reasoning, Some(Effort::High));
    assert_eq!(set.preview.as_deref(), Some("hello there"));
    assert_eq!(turn(None).await, Some(Effort::High));
    assert_eq!(turn(Some(Effort::Off)).await, Some(Effort::Off));
    assert_eq!(hub.set_reasoning(id, None).unwrap().reasoning, None);
    assert_eq!(turn(None).await, Some(Effort::Low));
    assert!(hub.set_reasoning(id + 1, None).is_err());
}

#[test]
fn a_renamed_conversation_keeps_its_title() {
    let (hub, _, _) = hub("rename");
    let id = hub.create("a", None).unwrap().id;
    assert_eq!(hub.rename(id, "  My\nplan ").unwrap().title, "Myplan");
    assert!(hub.rename(id, " \t ").is_err());
    assert!(hub.rename(id + 1, "x").is_err());
    let store = hub.team().store.clone().unwrap();
    let message = veloce_proto::Message::text(Role::User, "first words");
    store
        .append(&veloce_memory::chat_key(id), &message)
        .unwrap();
    assert_eq!(hub.conversation(id).unwrap().title, "Myplan");
}

#[tokio::test]
async fn a_conversation_runs_on_its_own_model() {
    let (hub, writer, folder) = hub("model");
    let id = hub.create("a", Some(folder.to_str().unwrap())).unwrap().id;
    let mut window = hub.open(id).unwrap();
    let chosen = hub.set_model(id, Some(("s", "other"))).await.unwrap();
    assert_eq!(chosen.model.as_deref(), Some("other"));
    // Closed, as after a change of folder.
    assert!(window.events.recv().await.is_err());

    for model in [Some("other"), None] {
        if model.is_none() {
            hub.set_model(id, None).await.unwrap();
        }
        let mut window = hub.open(id).unwrap();
        hub.send(id, "hi".into(), None).await.unwrap();
        while !window.events.recv().await.unwrap().ends_turn() {}
    }
    assert_eq!(*writer.models.lock().unwrap(), ["other", "m"]);
}

/// A cron spec, as the RPC `cron.add` and the `cron` tool build it.
fn cron_spec(name: &str) -> CronSpec {
    CronSpec {
        name: name.into(),
        schedule: "0 9 * * *".into(),
        prompt: "report".into(),
        conversation: None,
        title: None,
        enabled: true,
        catch_up: false,
        on_overlap: Overlap::Skip,
    }
}

#[test]
fn a_cron_job_is_changed_in_place() {
    let (hub, _, _) = hub("cron-update");
    let file = hub.team().global.join("bots/a.toml");
    let store = hub.team().store.clone().unwrap();
    let shared = store.create_conversation("a", None).unwrap().id;
    let foreign = store.create_conversation("b", None).unwrap().id;
    hub.add_cron_job("a", cron_spec("daily")).unwrap();
    hub.add_cron_job("a", cron_spec("other")).unwrap();
    // Both are due, and the watcher has not ticked yet. The first already
    // ran, in a conversation of its own.
    let own = store.create_conversation("a", None).unwrap().id;
    store
        .set_cronjob_conversation("a/daily", own, true)
        .unwrap();
    store.set_cronjob_run("a/daily", 5, 60, 7).unwrap();
    store.set_cronjob_next_run("a/other", Some(60)).unwrap();

    // The prompt alone: the due run, the history and the conversation stay.
    let mut spec = cron_spec("ignored");
    spec.prompt = "another prompt".into();
    let job = hub.update_cron_job("a/daily", spec.clone()).unwrap();
    assert_eq!(job.name, "daily");
    assert_eq!(job.prompt, "another prompt");
    assert_eq!((job.next_run, job.last_run), (Some(60), Some(5)));
    assert_eq!((job.last_ticket, job.conversation), (Some(7), Some(own)));
    assert!(job.dedicated);
    let other = store.cronjob("a/other").unwrap().unwrap();
    assert_eq!((other.next_run, other.enabled), (Some(60), true));

    // Refused: nothing is written.
    let before = std::fs::read_to_string(&file).unwrap();
    let mut bad = spec.clone();
    bad.schedule = "nope".into();
    assert!(hub.update_cron_job("a/daily", bad).is_err());
    let mut elsewhere = spec.clone();
    elsewhere.conversation = Some(foreign.to_string());
    assert!(hub.update_cron_job("a/daily", elsewhere).is_err());
    assert!(hub.update_cron_job("a/nope", spec.clone()).is_err());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), before);

    // A disabled job stays so; enabled again, it follows its new schedule.
    hub.set_cron_job_enabled("a/daily", true).unwrap();
    hub.set_cron_job_enabled("a/daily", false).unwrap();
    store
        .set_cronjob_next_run("a/daily", Some(i64::MAX / 2))
        .unwrap();
    spec.schedule = "* * * * *".into();
    spec.conversation = Some(shared.to_string());
    let job = hub.update_cron_job("a/daily", spec.clone()).unwrap();
    assert!(!job.enabled);
    assert_eq!((job.conversation, job.dedicated), (Some(shared), false));
    let job = hub.set_cron_job_enabled("a/daily", true).unwrap();
    let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_secs() as i64;
    assert!(job.next_run.unwrap() <= now + 60, "{job:?}");

    // No conversation named any more: its own, made at the next run.
    spec.conversation = None;
    let job = hub.update_cron_job("a/daily", spec).unwrap();
    assert_eq!((job.conversation, job.last_ticket), (None, Some(7)));
}

#[test]
fn cron_jobs_are_written_into_the_bot_file() {
    let (hub, _, _) = hub("cron-file");
    let file = hub.team().global.join("bots/a.toml");
    let store = hub.team().store.clone().unwrap();

    // Added: declared in the file and kept in the database.
    let job = hub.add_cron_job("a", cron_spec("daily")).unwrap();
    assert_eq!(job.id, "a/daily");
    assert!(job.enabled);
    assert!(job.next_run.is_some());
    assert!(!job.dedicated);
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("[[cron]]"), "{text}");
    assert!(text.contains("name = \"daily\""), "{text}");
    assert_eq!(
        store.cronjob("a/daily").unwrap().unwrap().schedule,
        "0 9 * * *"
    );
    // An id already taken is refused, in the base as in the file; so is
    // an unknown bot or a schedule that does not parse.
    assert!(hub.add_cron_job("a", cron_spec("daily")).is_err());
    assert!(hub.add_cron_job("nobody", cron_spec("daily")).is_err());
    let mut bad = cron_spec("bad");
    bad.schedule = "nope".into();
    assert!(hub.add_cron_job("a", bad).is_err());

    // Disabled: the file follows, and so does the base.
    let disabled = hub.set_cron_job_enabled("a/daily", false).unwrap();
    assert!(!disabled.enabled);
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("enabled = false"), "{text}");
    assert!(!store.cronjob("a/daily").unwrap().unwrap().enabled);
    // Re-enabled: the job runs again.
    let enabled = hub.set_cron_job_enabled("a/daily", true).unwrap();
    assert!(enabled.enabled);
    assert!(enabled.next_run.is_some());
    assert!(hub.set_cron_job_enabled("a/nope", true).is_err());

    // Removed: from the file and the base.
    hub.remove_cron_job("a/daily").unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(!text.contains("[[cron]]"), "{text}");
    assert_eq!(store.cronjob("a/daily").unwrap(), None);
    assert!(hub.remove_cron_job("a/daily").is_err());
}

#[test]
fn a_missing_folder_is_created_with_its_parents() {
    let (hub, _, folder) = hub("create-folder");
    let wanted = folder.join("new/deep/app");
    let made = hub.create("a", wanted.to_str()).unwrap();
    let real = wanted.canonicalize().unwrap();
    assert_eq!(made.folder, Some(real.display().to_string()));

    std::fs::write(wanted.join("kept.txt"), "x").unwrap();
    hub.create("a", wanted.to_str()).unwrap();
    assert_eq!(
        std::fs::read_to_string(wanted.join("kept.txt")).unwrap(),
        "x"
    );
}

#[test]
fn a_refused_conversation_creates_no_folder() {
    let (hub, _, folder) = hub("refused-folder");
    let home = folder.parent().unwrap().join("home");
    let refused = |bot: &str, wanted: &std::path::Path| {
        assert!(
            hub.create(bot, wanted.to_str()).is_err(),
            "{}",
            wanted.display()
        );
    };

    refused("nobody", &folder.join("new/app"));
    assert!(!folder.join("new").exists());

    let relative = format!("veloce-relative-{}", std::process::id());
    refused("a", std::path::Path::new(&relative));
    assert!(!std::path::Path::new(&relative).exists());

    refused("a", &folder.join("new/../other"));
    assert!(!folder.join("new").exists() && !folder.join("other").exists());

    refused("a", &home.join("new/app"));
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&home, folder.join("link")).unwrap();
        refused("a", &folder.join("link/new/app"));
        // A broken link among the parents: nothing is created through it.
        std::os::unix::fs::symlink(folder.join("gone"), folder.join("broken")).unwrap();
        refused("a", &folder.join("broken/app"));
        assert!(!folder.join("gone").exists());
    }
    assert!(!home.join("new").exists());

    std::fs::write(folder.join("file"), "x").unwrap();
    refused("a", &folder.join("file"));
    refused("a", &folder.join("file/new/app"));
    assert_eq!(std::fs::read_to_string(folder.join("file")).unwrap(), "x");
}

#[test]
fn a_bot_of_a_parent_project_opens_a_missing_folder() {
    let (hub, _, folder) = hub("project-folder");
    std::fs::create_dir_all(folder.join(".veloce/bots")).unwrap();
    std::fs::write(
        folder.join(".veloce/bots/local.toml"),
        "name='local'\nprovider='s'\nmodel='m'\n",
    )
    .unwrap();
    let wanted = folder.join("new/app");
    hub.create("local", wanted.to_str()).unwrap();
    assert!(wanted.is_dir());
}

#[tokio::test]
async fn a_folder_deleted_since_is_not_created_again() {
    let (hub, _, folder) = hub("deleted-folder");
    let wanted = folder.join("app");
    let id = hub.create("a", wanted.to_str()).unwrap().id;
    std::fs::remove_dir(&wanted).unwrap();
    assert!(hub.open(id).is_err());
    assert!(!wanted.exists());
}

#[tokio::test]
async fn what_was_said_out_loud_is_shown_without_the_instruction() {
    let (hub, _, _) = hub("spoken");
    let id = hub.create("a", None).unwrap().id;
    let mut events = hub.open(id).unwrap().events;
    hub.say(id, "Ça va ?".into(), None, Vec::new())
        .await
        .unwrap();
    hub.send(id, "typed".into(), None).await.unwrap();
    let mut seen = Vec::new();
    while seen.len() < 2 {
        let event = tokio::time::timeout(Duration::from_secs(5), events.recv());
        if let Event::UserMessage { text, spoken, .. } = event.await.unwrap().unwrap() {
            seen.push((text, spoken));
        }
    }
    assert_eq!(
        seen,
        [("Ça va ?".into(), true), ("typed".to_owned(), false)]
    );
}
