//! The cron jobs of the bots, from the `[[cron]]` tables of a bot file to the
//! durable ticket of each run: the conversation a job writes in, what its
//! ticket keeps, overlapping runs, a server that restarts, the ticks of the
//! watcher, the purges and the `cron` tool. The clock is paused, but the
//! schedules follow the real one: a test moves `next_run` in the registry
//! instead of waiting for a minute to pass.

mod script;

use std::sync::Arc;
use std::time::Duration;

use futures::stream;
use script::*;
use serde_json::{Value, json};
use tokio::sync::{Mutex, Semaphore};
use veloce_core::TaskStore;
use veloce_core::cron::PRUNE_MESSAGES;
use veloce_core::hub::Hub;
use veloce_memory::chat_key;
use veloce_proto::{
    ContentPart, CronJob, CronSpec, Event, Message, Overlap, Role, TaskInfo, TaskState, ToolCall,
};
use veloce_providers::{Chunk, ChunkStream, Provider, Request};

/// The `cron` tool reaches the hub through a static of the process, wired by
/// the last hub that synced its jobs: the servers of these tests run one at
/// a time.
static ALONE: Mutex<()> = Mutex::const_new(());

/// A schedule that never comes due during a test.
const YEARLY: &str = "0 9 1 1 *";

/// The line of a `[[cron]]` table that names the conversation `team log`.
const SHARED: &str = "conversation='team log'\n";

/// The scripted bots under `policy`, `lead` declaring these `[[cron]]` tables.
fn prepared(test: &str, policy: &str, tables: &str) -> Fixture {
    let f = fixture(test, policy);
    // The conversation dedicated to a job has no folder: without this, its
    // turns would work in the default folder of whoever runs the tests.
    let file = f.team.global.join("config.toml");
    let config = std::fs::read_to_string(&file).unwrap();
    let config = format!("default_folder = '{}'\n{config}", f.folder.display());
    std::fs::write(&file, config).unwrap();
    declare(&f, "lead", policy, tables);
    f
}

/// Writes the file of a bot again, with these `[[cron]]` tables.
fn declare(f: &Fixture, bot: &str, policy: &str, tables: &str) {
    let spec = format!(
        "name='{bot}'\nprovider='s'\nmodel='{bot}'\npolicy='{policy}'\n\
         tools=['ask','read','write','edit']\n{tables}"
    );
    let file = f.team.global.join(format!("bots/{bot}.toml"));
    std::fs::write(file, spec).unwrap();
}

/// A `[[cron]]` table of a bot file, with `more` lines of its own.
fn table(name: &str, prompt: &str, more: &str) -> String {
    format!("[[cron]]\nname='{name}'\nschedule='{YEARLY}'\nprompt='{prompt}'\n{more}")
}

/// Starts a server on the Veloce directory of the fixture, as `veloce serve`
/// does: the registry of tickets is opened, which interrupts those a former
/// server left running, then the `[[cron]]` tables are synced.
fn start(f: &Fixture) -> Arc<Hub> {
    let mut team = f.team.clone();
    // Each conversation brings its own folder.
    (team.folder, team.project) = (None, None);
    team.tasks = Some(Arc::new(TaskStore::open(f.store.clone()).unwrap()));
    let hub = Arc::new(Hub::new(team));
    hub.sync_cronjobs().unwrap();
    hub
}

/// A runtime for one life of a server: dropped, it takes with it everything
/// the server ran, as a process that stops does.
fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .start_paused(true)
        .build()
        .unwrap()
}

/// Unix time, in seconds, as the registry counts it.
fn now() -> i64 {
    std::time::UNIX_EPOCH.elapsed().unwrap().as_secs() as i64
}

/// A reply held until the test releases it.
fn held() -> (Arc<Semaphore>, Gate) {
    let held = Arc::new(Semaphore::new(0));
    (held.clone(), Gate::Held(held))
}

/// Waits for what `found` looks for, without ever hanging.
async fn wait_for<T>(mut found: impl FnMut() -> Option<T>) -> T {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let Some(value) = found() {
                return value;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("never happened")
}

/// Lets happen everything that can: the clock is paused, so the sleep only
/// ends once no task can go on.
async fn settle() {
    tokio::time::sleep(Duration::from_secs(1)).await;
}

/// A job as the registry holds it.
fn job(hub: &Hub, id: &str) -> CronJob {
    let jobs = hub.cronjobs().unwrap();
    let found = jobs.into_iter().find(|job| job.id == id);
    found.unwrap_or_else(|| panic!("no job {id}"))
}

/// Whether the next run of a job is still to come.
fn waits(job: &CronJob) -> bool {
    job.next_run.is_some_and(|next| next > now())
}

/// The tickets of a conversation, the oldest first.
fn tickets(hub: &Hub, conversation: i64) -> Vec<TaskInfo> {
    hub.tasks().unwrap().list(conversation).unwrap()
}

/// The ticket of a run once it is over.
async fn over(hub: &Hub, ticket: &TaskInfo) -> TaskInfo {
    wait_for(|| {
        let listed = tickets(hub, ticket.conversation);
        let mine = |t: &TaskInfo| t.id == ticket.id && t.state != TaskState::Running;
        listed.into_iter().find(mine)
    })
    .await
}

/// The text of each message, in order.
fn texts<'a>(messages: impl IntoIterator<Item = &'a Message>) -> Vec<String> {
    messages.into_iter().map(Message::plain_text).collect()
}

/// What a bot was asked: the last message of each of its requests.
fn asked(f: &Fixture, bot: &str) -> Vec<String> {
    let requests = f.script.requests(bot);
    texts(requests.iter().filter_map(|r| r.messages.last()))
}

/// The messages a conversation keeps, those a summary covers left out.
fn saved(f: &Fixture, conversation: i64) -> Vec<Message> {
    let (_, saved) = f.store.load(&chat_key(conversation)).unwrap();
    saved.into_iter().map(|(_, message)| message).collect()
}

/// Writes to a conversation as its human and gives the events of the turn. A
/// permission the bot asks for is refused.
async fn say(hub: &Hub, conversation: i64, text: &str) -> Vec<Event> {
    let mut window = hub.open(conversation).unwrap();
    hub.send(conversation, text.into(), None).await.unwrap();
    let mut events = Vec::new();
    loop {
        let next = tokio::time::timeout(Duration::from_secs(60), window.events.recv());
        let Ok(Ok(event)) = next.await else {
            panic!("stuck after {events:#?}");
        };
        if let Event::PermissionAsked { call_id, .. } = &event {
            let refused = hub.answer(conversation, call_id.clone(), false).await;
            assert!(refused.unwrap(), "{events:#?}");
        }
        let end = event.ends_turn();
        events.push(event);
        if end {
            return events;
        }
    }
}

/// A call of the `cron` tool.
fn cron(arguments: Value) -> (&'static str, Value) {
    ("cron", arguments)
}

/// What the calls of `lead` answered so far, as its last request tells them.
fn answers(f: &Fixture) -> Vec<(String, bool)> {
    let request = f.script.requests("lead").pop().unwrap();
    results(&request.messages)
}

/// The `[[cron]]` tables the file of `lead` declares, as the next start will
/// read them.
fn declared(f: &Fixture) -> Vec<CronSpec> {
    f.team.config().unwrap().bot("lead").unwrap().cron.clone()
}

/// Two jobs of `lead` that write in one conversation, the prompt of one
/// starting like the other's; gives that conversation too.
fn alike(test: &str) -> (Fixture, i64) {
    let tables = [
        table("daily", "the report of the day", SHARED),
        table("weekly", "the report", SHARED),
    ]
    .concat();
    let f = prepared(test, "yolo", &tables);
    let shared = f.store.create_conversation("lead", None).unwrap().id;
    f.store.rename(shared, "team log").unwrap();
    (f, shared)
}

/// Fills a conversation with `count` old messages, all but the last ten
/// covered by a summary, and gives their ids.
fn fill(f: &Fixture, conversation: i64, count: usize) -> Vec<i64> {
    let key = chat_key(conversation);
    let roles = [Role::User, Role::Assistant];
    let ids: Vec<i64> = (0..count)
        .map(|i| {
            let message = Message::text(roles[i % 2], format!("old words {i}"));
            f.store.append(&key, &message).unwrap()
        })
        .collect();
    let covered = ids[count - 11];
    f.store.summarize(&key, "the summary", covered).unwrap();
    ids
}

/// How many of these messages the conversation still keeps.
fn kept(f: &Fixture, conversation: i64, ids: &[i64]) -> usize {
    let key = chat_key(conversation);
    let found = |id: &&i64| f.store.recall(&key, **id).unwrap().is_some();
    ids.iter().filter(found).count()
}

/// A bot that says what it does before doing it: a word and a `read` first,
/// its answer once it has the result.
struct Chatty;

impl Provider for Chatty {
    fn stream(&self, request: Request) -> ChunkStream {
        let result = |p: &ContentPart| matches!(p, ContentPart::ToolResult { .. });
        let mut parts = request.messages.iter().flat_map(|m| &m.content);
        let chunks = if parts.any(result) {
            vec![Ok(Chunk::Text("the report".into())), Ok(done())]
        } else {
            let call = ToolCall {
                id: "1".into(),
                name: "read".into(),
                arguments: json!({"path": "note.txt"}),
            };
            vec![
                Ok(Chunk::Text("let me look".into())),
                Ok(Chunk::ToolCall(call)),
                Ok(done()),
            ]
        };
        Box::pin(stream::iter(chunks))
    }
}

#[tokio::test(start_paused = true)]
async fn a_job_with_a_title_opens_a_new_conversation_at_each_run() {
    let _alone = ALONE.lock().await;
    let tables = table("audit", "the audit", "title='Audit ({date})'\n");
    let f = prepared("cron-title", "yolo", &tables);
    let hub = start(&f);
    f.script.text("lead", "first audit");
    f.script.text("lead", "second audit");
    let first = hub.run_cron("lead/audit").await.unwrap();
    over(&hub, &first).await;
    let second = hub.run_cron("lead/audit").await.unwrap();
    let ended = over(&hub, &second).await;
    assert_eq!(ended.result.as_deref(), Some("second audit"));
    assert_ne!(second.conversation, first.conversation);
    let day = chrono::Local::now().format("%Y-%m-%d");
    for made in hub.conversations().unwrap() {
        assert_eq!(made.title, format!("Audit ({day})"));
    }
    // Nothing of the first run in the second conversation, and it is kept.
    assert_eq!(
        texts(&saved(&f, first.conversation)),
        ["the audit", "first audit"]
    );
    assert_eq!(
        texts(&saved(&f, second.conversation)),
        ["the audit", "second audit"]
    );
    let ran = job(&hub, "lead/audit");
    assert_eq!(ran.conversation, Some(second.conversation));
    assert!(ran.dedicated);

    // Without its title any more, the job leaves the last one opened.
    let mut spec = declared(&f).remove(0);
    spec.title = None;
    let job = hub.update_cron_job("lead/audit", spec).unwrap();
    assert_eq!(
        (job.conversation, job.dedicated, job.title),
        (None, false, None)
    );
    assert_eq!(job.last_ticket, Some(second.id));
}

#[tokio::test(start_paused = true)]
async fn a_job_without_a_conversation_gets_one_of_its_own_and_keeps_it() {
    let _alone = ALONE.lock().await;
    let tables = table("daily", "the daily report", "");
    let f = prepared("cron-dedicated", "yolo", &tables);
    let hub = start(&f);
    f.script.text("lead", "first report");
    f.script.text("lead", "second report");
    // Declared without a conversation: none exists before the first run.
    let synced = job(&hub, "lead/daily");
    assert_eq!(synced.conversation, None);
    assert!(!synced.dedicated);
    assert!(hub.conversations().unwrap().is_empty());

    // The first run creates `cron: daily`, a conversation of the bot for
    // this job alone.
    let first = hub.run_cron("lead/daily").await.unwrap();
    let ran = job(&hub, "lead/daily");
    assert_eq!(ran.conversation, Some(first.conversation));
    assert!(ran.dedicated);
    let created = hub.conversations().unwrap();
    assert_eq!(created.len(), 1);
    assert_eq!(created[0].id, first.conversation);
    assert_eq!(created[0].title, "cron: daily");
    assert_eq!(created[0].bot, "lead");
    over(&hub, &first).await;

    // The second run writes in the same one: no conversation is created.
    let second = hub.run_cron("lead/daily").await.unwrap();
    assert_eq!(second.conversation, first.conversation);
    over(&hub, &second).await;
    assert_eq!(hub.conversations().unwrap().len(), 1);
    let ran = job(&hub, "lead/daily");
    assert_eq!(ran.conversation, Some(first.conversation));
    assert!(ran.dedicated);
    // One history: the second turn follows the first.
    assert_eq!(
        texts(&saved(&f, first.conversation)),
        [
            "the daily report",
            "first report",
            "the daily report",
            "second report",
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn the_ticket_of_a_run_ends_with_the_last_words_of_the_bot() {
    let _alone = ALONE.lock().await;
    let tables = table("daily", "the daily report", "");
    let mut f = prepared("cron-ticket", "yolo", &tables);
    f.team.providers = Arc::new(|_, _| Ok(Arc::new(Chatty)));
    std::fs::write(f.folder.join("note.txt"), "the numbers").unwrap();
    let hub = start(&f);
    // The time of the job has come.
    let past = now() - 60;
    f.store
        .set_cronjob_next_run("lead/daily", Some(past))
        .unwrap();

    // A run is a durable ticket of kind `cron`, from the bot to itself.
    let ticket = hub.run_cron("lead/daily").await.unwrap();
    assert_eq!(ticket.kind, "cron");
    assert_eq!(ticket.state, TaskState::Running);
    assert_eq!(ticket.caller, "lead");
    assert_eq!(ticket.target, "lead");
    // The job keeps when it ran, as which ticket, and when it runs next.
    let ran = job(&hub, "lead/daily");
    assert_eq!(ran.last_ticket, Some(ticket.id));
    let at = ran.last_run.unwrap();
    assert!((past..=now()).contains(&at), "{ran:?}");
    assert!(waits(&ran), "{ran:?}");

    // The bot says a word, reads a file, then answers: the ticket is done
    // with the answer, not with what came before the call.
    let done = over(&hub, &ticket).await;
    assert_eq!(done.state, TaskState::Done);
    assert_eq!(done.result.as_deref(), Some("the report"));
    assert_eq!(done.is_error, Some(false));
    assert!(done.ended.is_some());
    let turn = saved(&f, ticket.conversation);
    assert_eq!(
        texts(&turn),
        ["the daily report", "let me look", "", "the report"]
    );
    let read = results(&turn);
    assert_eq!(read.len(), 1, "{read:?}");
    assert!(read[0].0.contains("the numbers"), "{read:?}");
    assert!(!read[0].1, "{read:?}");
}

#[tokio::test(start_paused = true)]
async fn a_run_is_skipped_while_the_previous_one_still_goes() {
    let _alone = ALONE.lock().await;
    let tables = table("daily", "the daily report", "");
    let f = prepared("cron-skip", "yolo", &tables);
    let hub = start(&f);
    let (held, gate) = held();
    f.script.on("lead", gate, Reply::Text("first report"));
    let first = hub.run_cron("lead/daily").await.unwrap();

    // The next occurrence comes while the bot still works on the first.
    f.store
        .set_cronjob_next_run("lead/daily", Some(now() - 60))
        .unwrap();
    let refused = hub.run_cron("lead/daily").await.unwrap_err().to_string();
    let running = format!("ticket #{} is still running", first.id);
    assert!(refused.contains("skipped"), "{refused}");
    assert!(refused.contains(&running), "{refused}");
    // Nothing started; only the next run moved, to the occurrence after.
    let skipped = job(&hub, "lead/daily");
    assert!(waits(&skipped), "{skipped:?}");
    assert_eq!(skipped.last_ticket, Some(first.id));
    settle().await;
    let listed = tickets(&hub, first.conversation);
    assert_eq!(listed.len(), 1, "{listed:#?}");
    assert_eq!(listed[0].state, TaskState::Running);
    assert_eq!(asked(&f, "lead"), ["the daily report"]);

    // Once the first run is over, the job runs again.
    held.add_permits(1);
    let done = over(&hub, &first).await;
    assert_eq!(done.result.as_deref(), Some("first report"));
    let second = hub.run_cron("lead/daily").await.unwrap();
    assert_eq!(over(&hub, &second).await.state, TaskState::Done);
    assert_eq!(tickets(&hub, first.conversation).len(), 2);
}

#[tokio::test(start_paused = true)]
async fn an_overlapping_run_starts_when_the_job_allows_it() {
    let _alone = ALONE.lock().await;
    let tables = table("daily", "the daily report", "on_overlap='allow'\n");
    let f = prepared("cron-allow", "yolo", &tables);
    let hub = start(&f);
    let (held, gate) = held();
    f.script.on("lead", gate, Reply::Text("first report"));
    f.script.text("lead", "second report");
    let first = hub.run_cron("lead/daily").await.unwrap();

    // The bot still works on the first run: a second one starts all the
    // same, as another ticket of the same conversation.
    let second = hub.run_cron("lead/daily").await.unwrap();
    assert_ne!(second.id, first.id);
    assert_eq!(second.conversation, first.conversation);
    let listed = tickets(&hub, first.conversation);
    assert_eq!(listed.len(), 2, "{listed:#?}");
    assert!(listed.iter().all(|t| t.state == TaskState::Running));
    assert_eq!(job(&hub, "lead/daily").last_ticket, Some(second.id));

    // The bot is asked twice, one turn after the other, and both end.
    held.add_permits(1);
    assert_eq!(over(&hub, &first).await.state, TaskState::Done);
    assert_eq!(over(&hub, &second).await.state, TaskState::Done);
    let prompts = asked(&f, "lead");
    assert_eq!(prompts, ["the daily report", "the daily report"]);
    assert_eq!(hub.conversations().unwrap().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn overlapping_runs_each_keep_their_own_answer() {
    let _alone = ALONE.lock().await;
    let tables = table("daily", "the daily report", "on_overlap='allow'\n");
    let f = prepared("cron-allow-answers", "yolo", &tables);
    let hub = start(&f);
    let (held, gate) = held();
    f.script.on("lead", gate, Reply::Text("first report"));
    f.script.text("lead", "second report");
    let first = hub.run_cron("lead/daily").await.unwrap();
    let second = hub.run_cron("lead/daily").await.unwrap();
    held.add_permits(1);

    // Each ticket ends with what the bot answered to its own run.
    let first = over(&hub, &first).await;
    let second = over(&hub, &second).await;
    assert_eq!(first.result.as_deref(), Some("first report"));
    assert_eq!(second.result.as_deref(), Some("second report"));
}

#[test]
fn a_run_cut_by_a_restart_is_interrupted_and_never_replayed() {
    let _alone = ALONE.blocking_lock();
    let tables = table("daily", "the daily report", "");
    let f = prepared("cron-restart", "yolo", &tables);
    // The bot never answers the first server: its run still goes when the
    // server stops.
    let (_held, gate) = held();
    f.script.on("lead", gate, Reply::Text("never said"));
    let server = runtime();
    let cut = server.block_on(async {
        let hub = start(&f);
        let ticket = hub.run_cron("lead/daily").await.unwrap();
        wait_for(|| f.script.requests("lead").pop()).await;
        ticket
    });
    let left = f.store.task(cut.id).unwrap().unwrap();
    assert_eq!(left.state, TaskState::Running);
    drop(server);
    // An occurrence passes while no server runs.
    f.store
        .set_cronjob_next_run("lead/daily", Some(now() - 3600))
        .unwrap();

    let server = runtime();
    server.block_on(async {
        let hub = start(&f);
        // Opening the registry interrupts the ticket: nobody works on it.
        let listed = tickets(&hub, cut.conversation);
        assert_eq!(listed.len(), 1, "{listed:#?}");
        assert_eq!(listed[0].state, TaskState::Interrupted);
        assert_eq!(listed[0].result, None);
        assert!(listed[0].ended.is_some());
        // Without `catch_up` the occurrence missed is not run: the sync
        // gave the job a next run from now, and a tick starts nothing.
        let synced = job(&hub, "lead/daily");
        assert!(waits(&synced), "{synced:?}");
        assert_eq!(synced.last_ticket, Some(cut.id));
        assert_eq!(hub.run_due_crons().await.unwrap(), 0);
        settle().await;
        assert_eq!(tickets(&hub, cut.conversation).len(), 1);
        assert_eq!(asked(&f, "lead"), ["the daily report"]);

        // The interrupted ticket does not hold the job back: its next run
        // starts, in the same conversation.
        let next = hub.run_cron("lead/daily").await.unwrap();
        assert_eq!(next.conversation, cut.conversation);
        let done = over(&hub, &next).await;
        assert_eq!(done.result.as_deref(), Some("ok"));
        let listed = tickets(&hub, cut.conversation);
        assert_eq!(listed[0].state, TaskState::Interrupted);
        assert_eq!(listed[1].state, TaskState::Done);
    });
}

#[tokio::test(start_paused = true)]
async fn a_catch_up_job_runs_once_for_the_occurrence_it_missed() {
    let _alone = ALONE.lock().await;
    let tables = table("daily", "the daily report", "catch_up=true\n");
    let f = prepared("cron-catch-up", "yolo", &tables);
    // A first server knows the job; its time comes while no server runs.
    drop(start(&f));
    let missed = now() - 3600;
    f.store
        .set_cronjob_next_run("lead/daily", Some(missed))
        .unwrap();

    // The sync of the next start keeps the occurrence, and the first tick
    // runs it.
    let hub = start(&f);
    assert_eq!(job(&hub, "lead/daily").next_run, Some(missed));
    assert_eq!(hub.run_due_crons().await.unwrap(), 1);
    let ran = job(&hub, "lead/daily");
    assert!(waits(&ran), "{ran:?}");
    let ticket = tickets(&hub, ran.conversation.unwrap()).remove(0);
    assert_eq!(over(&hub, &ticket).await.state, TaskState::Done);
    // Once, however long the server was down.
    assert_eq!(hub.run_due_crons().await.unwrap(), 0);
    settle().await;
    assert_eq!(asked(&f, "lead"), ["the daily report"]);
}

#[tokio::test(start_paused = true)]
async fn the_jobs_of_a_bot_whose_file_does_not_read_wait_for_its_repair() {
    let _alone = ALONE.lock().await;
    let f = prepared("cron-broken", "yolo", "");
    declare(&f, "x", "yolo", &table("daily", "the daily report", ""));
    drop(start(&f));
    let file = f.team.global.join("bots/x.toml");
    let good = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, "name='x'\nprovider=").unwrap();

    // The server starts; the job stays enabled, but cannot run nor change.
    let hub = start(&f);
    assert!(hub.bots().unwrap().contains(&"lead".to_owned()));
    assert!(hub.broken_bots().unwrap()["x"].contains("x.toml"));
    assert!(job(&hub, "x/daily").enabled);
    for refused in [
        hub.run_cron("x/daily").await.map(drop),
        hub.set_cron_job_enabled("x/daily", false).map(drop),
        hub.remove_cron_job("x/daily"),
    ] {
        assert!(refused.unwrap_err().to_string().contains("x.toml"));
    }

    // Repaired, it runs without a restart.
    std::fs::write(&file, good).unwrap();
    let ticket = hub.run_cron("x/daily").await.unwrap();
    assert_eq!(over(&hub, &ticket).await.state, TaskState::Done);
}

#[tokio::test(start_paused = true)]
async fn an_occurrence_that_does_not_start_is_told_until_a_run_starts() {
    let _alone = ALONE.lock().await;
    let tables = [
        table("daily", "the daily report", ""),
        table("caught", "the caught report", "catch_up=true\n"),
    ]
    .concat();
    let f = prepared("cron-missed", "yolo", &tables);
    drop(start(&f));
    // The time of both passes while no server runs: one is missed, the other
    // is still to be caught up.
    let past = now() - 3600;
    for id in ["lead/daily", "lead/caught"] {
        f.store.set_cronjob_next_run(id, Some(past)).unwrap();
    }
    let hub = start(&f);
    let daily = job(&hub, "lead/daily");
    assert_eq!((daily.missed_run, daily.missed_why), (Some(past), None));
    assert_eq!(job(&hub, "lead/caught").missed_run, None);
    // Another start with nothing passed keeps what is told.
    drop(hub);
    let hub = start(&f);
    assert_eq!(job(&hub, "lead/daily").missed_run, Some(past));

    // Its file does not read when its time comes: the reason is kept.
    let file = f.team.global.join("bots/lead.toml");
    let good = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, "name='lead'\nprovider=").unwrap();
    let due = now() - 5;
    f.store
        .set_cronjob_next_run("lead/daily", Some(due))
        .unwrap();
    assert_eq!(hub.run_due_crons().await.unwrap(), 0);
    let daily = job(&hub, "lead/daily");
    assert_eq!(daily.missed_run, Some(due));
    assert!(daily.missed_why.unwrap().contains("lead.toml"));

    // Repaired, it runs: nothing is missed any more.
    std::fs::write(&file, good).unwrap();
    let ticket = hub.run_cron("lead/daily").await.unwrap();
    over(&hub, &ticket).await;
    assert_eq!(job(&hub, "lead/daily").missed_run, None);
}

#[tokio::test(start_paused = true)]
async fn the_jobs_of_a_retired_bot_are_disabled_at_the_next_start() {
    let _alone = ALONE.lock().await;
    let f = prepared("cron-retired", "yolo", "");
    let orphan = table("orphan", "the orphan report", "");
    declare(&f, "x", "yolo", &orphan);
    let hub = start(&f);
    assert!(job(&hub, "x/orphan").enabled);
    drop(hub);
    // The bot is retired while no server runs, and the time of its job
    // comes.
    std::fs::remove_file(f.team.global.join("bots/x.toml")).unwrap();
    f.store
        .set_cronjob_next_run("x/orphan", Some(now() - 60))
        .unwrap();

    // The job stays listed, disabled: no tick starts it, nor a run by hand.
    let hub = start(&f);
    let orphan = job(&hub, "x/orphan");
    assert!(!orphan.enabled, "{orphan:?}");
    assert_eq!(hub.run_due_crons().await.unwrap(), 0);
    let refused = hub.run_cron("x/orphan").await.unwrap_err().to_string();
    assert!(refused.contains("is disabled"), "{refused}");
    assert_eq!(job(&hub, "x/orphan").last_ticket, None);
}

#[tokio::test(start_paused = true)]
async fn a_tick_runs_the_enabled_jobs_whose_time_has_come_and_no_other() {
    let _alone = ALONE.lock().await;
    let tables = [
        table("due", "the due report", ""),
        table("later", "the later report", ""),
        table("off", "the off report", "enabled=false\n"),
    ]
    .concat();
    let f = prepared("cron-due", "yolo", &tables);
    let hub = start(&f);
    // The time of two of them has come, as far as the registry knows.
    let past = now() - 60;
    for id in ["lead/due", "lead/off"] {
        f.store.set_cronjob_next_run(id, Some(past)).unwrap();
    }
    let later = job(&hub, "lead/later");
    assert!(waits(&later), "{later:?}");

    // The tick starts the one that is enabled and due.
    assert_eq!(hub.run_due_crons().await.unwrap(), 1);
    let due = job(&hub, "lead/due");
    let ticket = tickets(&hub, due.conversation.unwrap()).remove(0);
    assert_eq!(due.last_ticket, Some(ticket.id));
    assert_eq!(over(&hub, &ticket).await.state, TaskState::Done);
    assert_eq!(asked(&f, "lead"), ["the due report"]);
    // The others are as they were: one waits for its time, one is disabled.
    assert_eq!(job(&hub, "lead/later"), later);
    let off = job(&hub, "lead/off");
    assert_eq!(off.last_ticket, None);
    assert_eq!(off.next_run, Some(past));

    // The job that ran waits for its next occurrence: the next tick starts
    // nothing.
    assert!(waits(&due), "{due:?}");
    assert_eq!(hub.run_due_crons().await.unwrap(), 0);
    settle().await;
    assert_eq!(asked(&f, "lead"), ["the due report"]);
    assert_eq!(hub.conversations().unwrap().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_job_that_cannot_start_waits_for_its_next_occurrence() {
    let _alone = ALONE.lock().await;
    let f = prepared("cron-orphan", "yolo", "");
    let orphan = table("orphan", "the orphan report", "");
    let alive = table("alive", "the alive report", "");
    declare(&f, "x", "yolo", &orphan);
    declare(&f, "y", "yolo", &alive);
    let hub = start(&f);
    // The bot of the first job is retired while the server runs, and the
    // time of both jobs comes.
    let file = f.team.global.join("bots/x.toml");
    let retired = std::fs::read_to_string(&file).unwrap();
    std::fs::remove_file(&file).unwrap();
    let past = now() - 60;
    for id in ["x/orphan", "y/alive"] {
        f.store.set_cronjob_next_run(id, Some(past)).unwrap();
    }

    // The tick starts the other job, and moves the next run of the one it
    // could not start.
    assert_eq!(hub.run_due_crons().await.unwrap(), 1);
    let orphan = job(&hub, "x/orphan");
    assert!(waits(&orphan), "{orphan:?}");
    assert_eq!(orphan.last_run, None);
    assert_eq!(orphan.last_ticket, None);
    assert_eq!(orphan.conversation, None);
    let alive = job(&hub, "y/alive");
    let ticket = tickets(&hub, alive.conversation.unwrap()).remove(0);
    assert_eq!(over(&hub, &ticket).await.state, TaskState::Done);

    // The bot is back: the job is not tried again at the next tick, it
    // waits for its occurrence.
    std::fs::write(&file, retired).unwrap();
    assert_eq!(hub.run_due_crons().await.unwrap(), 0);
    settle().await;
    assert!(f.script.requests("x").is_empty());
    assert_eq!(job(&hub, "x/orphan"), orphan);
    assert_eq!(hub.conversations().unwrap().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn the_answer_of_a_run_is_not_given_again_to_the_next_turn() {
    let _alone = ALONE.lock().await;
    let tables = table("daily", "the daily report", "");
    let f = prepared("cron-answer", "yolo", &tables);
    let hub = start(&f);
    f.script.text("lead", "the report");
    let ticket = hub.run_cron("lead/daily").await.unwrap();
    let done = over(&hub, &ticket).await;
    assert_eq!(done.result.as_deref(), Some("the report"));
    // Whatever the ticket had to hand over is handed over by now.
    settle().await;

    // The human then writes in the conversation of the job.
    f.script.text("lead", "welcome");
    let events = say(&hub, ticket.conversation, "thanks").await;
    let answered = |e: &Event| matches!(e, Event::AskAnswered { .. });
    assert!(!events.iter().any(answered), "{events:#?}");
    // The bot reads its report once, where it wrote it: no answer of a
    // ticket comes with the message.
    let request = f.script.requests("lead").pop().unwrap();
    let answer = |p: &ContentPart| matches!(p, ContentPart::Answer { .. });
    let mut parts = request.messages.iter().flat_map(|m| &m.content);
    assert!(!parts.any(answer), "{request:?}");
    let read = texts(&request.messages);
    assert_eq!(read, ["the daily report", "the report", "thanks"]);
    // Nor is one kept in the history.
    assert_eq!(
        texts(&saved(&f, ticket.conversation)),
        ["the daily report", "the report", "thanks", "welcome"]
    );
}

#[tokio::test(start_paused = true)]
async fn restarting_the_ticket_of_a_run_runs_its_job_again() {
    let _alone = ALONE.lock().await;
    let tables = table("daily", "the daily report", "");
    let f = prepared("cron-again", "yolo", &tables);
    let hub = start(&f);
    f.script.text("lead", "first report");
    f.script.text("lead", "second report");
    let first = hub.run_cron("lead/daily").await.unwrap();
    let first = over(&hub, &first).await;

    // The restart is a new run of the job: a new ticket of kind `cron`, in
    // the conversation of the job.
    let conversation = first.conversation;
    let second = hub.restart_task(conversation, first.id).await.unwrap();
    assert_ne!(second.id, first.id);
    assert_eq!(second.kind, "cron");
    assert_eq!(second.conversation, conversation);
    assert_eq!(second.state, TaskState::Running);
    assert_eq!(job(&hub, "lead/daily").last_ticket, Some(second.id));
    // The bot is asked the prompt again, by a turn of its conversation,
    // and the new ticket ends with the new answer.
    let second = over(&hub, &second).await;
    assert_eq!(second.result.as_deref(), Some("second report"));
    assert_eq!(second.is_error, Some(false));
    assert_eq!(
        texts(&saved(&f, conversation)),
        [
            "the daily report",
            "first report",
            "the daily report",
            "second report",
        ]
    );
    // The first ticket stays as it ended, and no conversation was created.
    assert_eq!(tickets(&hub, conversation), [first, second]);
    assert_eq!(hub.conversations().unwrap().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn the_ticket_of_a_job_that_is_gone_is_not_restarted() {
    let _alone = ALONE.lock().await;
    let tables = table("daily", "the daily report", "");
    let f = prepared("cron-again-gone", "yolo", &tables);
    let hub = start(&f);
    let ticket = hub.run_cron("lead/daily").await.unwrap();
    let ticket = over(&hub, &ticket).await;
    hub.remove_cron_job("lead/daily").unwrap();

    // No job to run again, and the prompt is no question to ask as an
    // `ask` would: the restart is refused.
    let refused = hub.restart_task(ticket.conversation, ticket.id).await;
    let refused = refused.unwrap_err().to_string();
    assert!(refused.contains("no longer exists"), "{refused}");
    settle().await;
    assert_eq!(tickets(&hub, ticket.conversation), [ticket]);
    assert_eq!(asked(&f, "lead"), ["the daily report"]);
}

#[tokio::test(start_paused = true)]
async fn restarting_a_ticket_runs_its_own_job_among_those_of_the_conversation() {
    let _alone = ALONE.lock().await;
    let (f, shared) = alike("cron-again-own");
    let hub = start(&f);
    let weekly = hub.run_cron("lead/weekly").await.unwrap();
    let weekly = over(&hub, &weekly).await;

    // The ticket of the weekly job is restarted: the weekly job runs, not
    // the one whose prompt starts the same way.
    let again = hub.restart_task(shared, weekly.id).await.unwrap();
    over(&hub, &again).await;
    assert_eq!(asked(&f, "lead"), ["the report", "the report"]);
    assert_eq!(job(&hub, "lead/weekly").last_ticket, Some(again.id));
    assert_eq!(job(&hub, "lead/daily").last_ticket, None);
}

#[tokio::test(start_paused = true)]
async fn restarting_an_older_ticket_runs_its_own_job_too() {
    let _alone = ALONE.lock().await;
    let (f, shared) = alike("cron-again-older");
    let hub = start(&f);
    // The weekly job ran twice: its first ticket is no longer its last.
    let older = hub.run_cron("lead/weekly").await.unwrap();
    let older = over(&hub, &older).await;
    let last = hub.run_cron("lead/weekly").await.unwrap();
    over(&hub, &last).await;

    // That older ticket is restarted: the weekly job runs once more.
    let again = hub.restart_task(shared, older.id).await.unwrap();
    over(&hub, &again).await;
    assert_eq!(asked(&f, "lead"), ["the report"; 3]);
    assert_eq!(job(&hub, "lead/weekly").last_ticket, Some(again.id));
    assert_eq!(job(&hub, "lead/daily").last_ticket, None);
}

#[tokio::test(start_paused = true)]
async fn a_run_never_purges_a_conversation_its_job_shares() {
    let _alone = ALONE.lock().await;
    let tables = table("daily", "the daily report", SHARED);
    let f = prepared("cron-shared", "yolo", &tables);
    // The conversation the table names, by its title: the human and the bot
    // have used it for long, and most of it is summarized.
    let shared = f.store.create_conversation("lead", None).unwrap().id;
    f.store.rename(shared, "team log").unwrap();
    let old = fill(&f, shared, PRUNE_MESSAGES + 60);
    let hub = start(&f);
    let synced = job(&hub, "lead/daily");
    assert_eq!(synced.conversation, Some(shared));
    assert!(!synced.dedicated);

    // The run writes there, and leaves every old message where it is.
    let ticket = hub.run_cron("lead/daily").await.unwrap();
    assert_eq!(ticket.conversation, shared);
    let done = over(&hub, &ticket).await;
    assert_eq!(done.result.as_deref(), Some("ok"));
    assert_eq!(kept(&f, shared, &old), old.len());
    let ran = job(&hub, "lead/daily");
    assert_eq!(ran.conversation, Some(shared));
    assert!(!ran.dedicated);
    assert_eq!(hub.conversations().unwrap().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_run_purges_the_old_messages_of_a_conversation_of_its_own() {
    let _alone = ALONE.lock().await;
    let tables = table("daily", "the daily report", "");
    let f = prepared("cron-purged", "yolo", &tables);
    let hub = start(&f);
    let first = hub.run_cron("lead/daily").await.unwrap();
    over(&hub, &first).await;
    let conversation = first.conversation;
    // Many runs later the conversation is long, most of it summarized, and
    // the server starts again.
    drop(hub);
    settle().await;
    let key = chat_key(conversation);
    let (_, turn) = f.store.load(&key).unwrap();
    let mut old: Vec<i64> = turn.iter().map(|(id, _)| *id).collect();
    old.extend(fill(&f, conversation, PRUNE_MESSAGES + 60));
    let hub = start(&f);

    // The next run keeps the last messages only: the oldest ones go, which
    // the summary covers. Its turn has written nothing yet.
    let (held, gate) = held();
    f.script.on("lead", gate, Reply::Text("the report"));
    let second = hub.run_cron("lead/daily").await.unwrap();
    assert_eq!(second.conversation, conversation);
    assert_eq!(kept(&f, conversation, &old), PRUNE_MESSAGES);
    let gone = old.len() - PRUNE_MESSAGES;
    assert!(f.store.recall(&key, old[gone - 1]).unwrap().is_none());
    assert!(f.store.recall(&key, old[gone]).unwrap().is_some());
    // The run goes on as any other, over what is left.
    held.add_permits(1);
    let done = over(&hub, &second).await;
    assert_eq!(done.result.as_deref(), Some("the report"));
    assert_eq!(kept(&f, conversation, &old), PRUNE_MESSAGES);
}

#[tokio::test(start_paused = true)]
async fn a_job_never_follows_the_number_of_its_deleted_conversation() {
    let _alone = ALONE.lock().await;
    let tables = table("daily", "the daily report", "");
    let f = prepared("cron-number", "yolo", &tables);
    let hub = start(&f);
    let first = hub.run_cron("lead/daily").await.unwrap();
    over(&hub, &first).await;
    // The human deletes the conversation of the job, then opens one with
    // another bot: it takes the number that was freed.
    hub.delete_conversation(first.conversation).await.unwrap();
    let other = hub.create("x", None).unwrap().id;
    assert_eq!(other, first.conversation);

    // The next run gets a conversation of its own again: the other bot is
    // asked nothing.
    let second = hub.run_cron("lead/daily").await.unwrap();
    assert_ne!(second.conversation, other);
    over(&hub, &second).await;
    assert!(f.script.requests("x").is_empty());
    assert!(saved(&f, other).is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_bot_adds_and_removes_its_jobs_in_the_registry_and_in_its_file() {
    let _alone = ALONE.lock().await;
    let f = prepared("cron-tool", "yolo", "");
    let hub = start(&f);
    let file = f.team.global.join("bots/lead.toml");
    let conversation = hub.create("lead", None).unwrap().id;

    // `add`: the job is in the registry, with a first next run.
    let add = json!({
        "action": "add",
        "name": "weekly",
        "schedule": "0 9 * * MON",
        "prompt": "the weekly report",
    });
    f.script.calls("lead", vec![cron(add)]);
    f.script.text("lead", "planned");
    say(&hub, conversation, "plan the weekly report").await;
    let told = ok("cron job `weekly` added (`0 9 * * MON`)");
    assert_eq!(answers(&f), [told]);
    let added = job(&hub, "lead/weekly");
    assert_eq!(added.bot, "lead");
    assert_eq!(added.schedule, "0 9 * * MON");
    assert_eq!(added.prompt, "the weekly report");
    assert!(added.enabled);
    assert!(waits(&added), "{added:?}");
    // It is declared in the file of the bot too, as a `[[cron]]` table: the
    // sync of the next start leaves the job as it is.
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("[[cron]]"), "{text}");
    let weekly = CronSpec {
        name: "weekly".into(),
        schedule: "0 9 * * MON".into(),
        prompt: "the weekly report".into(),
        conversation: None,
        title: None,
        enabled: true,
        catch_up: false,
        on_overlap: Overlap::Skip,
    };
    assert_eq!(declared(&f), [weekly]);
    hub.sync_cronjobs().unwrap();
    assert_eq!(job(&hub, "lead/weekly"), added);

    // `remove`: the job leaves the registry and the file.
    let remove = json!({"action": "remove", "name": "weekly"});
    f.script.calls("lead", vec![cron(remove)]);
    f.script.text("lead", "dropped");
    say(&hub, conversation, "drop it").await;
    let told = ok("cron job `weekly` removed; its tickets are kept");
    assert_eq!(answers(&f).pop(), Some(told));
    assert!(hub.cronjobs().unwrap().is_empty());
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(!text.contains("[[cron]]"), "{text}");
    assert!(declared(&f).is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_bot_is_told_why_the_job_it_adds_is_refused() {
    let _alone = ALONE.lock().await;
    let f = prepared("cron-tool-refused", "yolo", "");
    let hub = start(&f);
    let file = f.team.global.join("bots/lead.toml");
    let conversation = hub.create("lead", None).unwrap().id;
    let add = |name: &str, schedule: &str| {
        cron(json!({"action": "add", "name": name, "schedule": schedule, "prompt": "report"}))
    };
    // A name with a `/`, which would not fit the id `<bot>/<name>`, then a
    // schedule that is no cron expression.
    let calls = vec![add("a/b", "0 9 * * *"), add("nightly", "every night")];
    f.script.calls("lead", calls);
    f.script.text("lead", "never mind");
    say(&hub, conversation, "plan them").await;

    // Each refusal is an error of the call, which names what is wrong.
    let refused = answers(&f);
    assert_eq!(refused.len(), 2, "{refused:?}");
    assert!(refused.iter().all(|(_, is_error)| *is_error));
    assert!(
        refused[0].0.starts_with("invalid job name `a/b`"),
        "{refused:?}"
    );
    assert!(
        refused[1].0.starts_with("invalid schedule `every night`"),
        "{refused:?}"
    );
    // Nothing was written, in the registry or in the file.
    assert!(hub.cronjobs().unwrap().is_empty());
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(!text.contains("[[cron]]"), "{text}");
}

#[tokio::test(start_paused = true)]
async fn a_strict_bot_lists_its_jobs_but_must_ask_before_it_adds_one() {
    let _alone = ALONE.lock().await;
    let tables = table("daily", "the daily report", "");
    let f = prepared("cron-tool-strict", "strict", &tables);
    let hub = start(&f);
    let conversation = hub.create("lead", None).unwrap().id;
    let add = json!({
        "action": "add",
        "name": "weekly",
        "schedule": "0 9 * * MON",
        "prompt": "the weekly report",
    });
    f.script
        .calls("lead", vec![cron(json!({"action": "list"}))]);
    f.script.calls("lead", vec![cron(add)]);
    f.script.text("lead", "as you wish");
    let events = say(&hub, conversation, "what runs? add a weekly report").await;

    // One permission was asked, for the call that changes the jobs of the
    // bot, and the human refused it.
    let adding = events.iter().find_map(|e| match e {
        Event::ToolCallRequested { call, .. } if call.arguments["action"] == "add" => {
            Some(call.id.as_str())
        }
        _ => None,
    });
    let requested: Vec<(&str, &str, &str)> = events
        .iter()
        .filter_map(|e| match e {
            Event::PermissionAsked {
                call_id,
                summary,
                reason,
                ..
            } => Some((call_id.as_str(), summary.as_str(), reason.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(
        requested,
        [(adding.unwrap(), "cron lead", "strict profile")],
        "{events:#?}"
    );
    // `list` answered without asking; `add` was refused, and added nothing.
    let answered = answers(&f);
    assert_eq!(answered.len(), 2, "{answered:?}");
    let (listed, is_error) = &answered[0];
    assert!(!is_error, "{answered:?}");
    assert!(
        listed.starts_with("daily (`0 9 1 1 *`): enabled, next run at "),
        "{answered:?}"
    );
    assert_eq!(answered[1], ("refused by the user".to_owned(), true));
    assert_eq!(hub.cronjobs().unwrap().len(), 1);
    assert_eq!(declared(&f).len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_job_enabled_again_waits_for_its_next_occurrence() {
    let _alone = ALONE.lock().await;
    let tables = table("daily", "the daily report", "catch_up=true\n");
    let f = prepared("cron-enable-again", "yolo", &tables);
    let hub = start(&f);
    // Disabled, and its occurrence passes meanwhile.
    hub.set_cron_job_enabled("lead/daily", false).unwrap();
    let past = now() - 3600;
    f.store
        .set_cronjob_next_run("lead/daily", Some(past))
        .unwrap();

    // Enabled again: what passed while it was off was not missed, even for
    // a job that catches up. The next run is to come, and a tick starts
    // nothing.
    let enabled = hub.set_cron_job_enabled("lead/daily", true).unwrap();
    assert!(enabled.enabled);
    assert!(waits(&enabled), "{enabled:?}");
    assert_eq!(job(&hub, "lead/daily"), enabled);
    assert_eq!(hub.run_due_crons().await.unwrap(), 0);
    settle().await;
    assert!(f.script.requests("lead").is_empty());
    // The file says so too: the next start keeps it enabled.
    assert!(declared(&f)[0].enabled);
}

#[tokio::test(start_paused = true)]
async fn a_job_out_of_its_file_cannot_be_enabled_and_one_of_a_retired_bot_is_removed() {
    let _alone = ALONE.lock().await;
    let tables = table("daily", "the daily report", "");
    let f = prepared("cron-enable-gone", "yolo", &tables);
    declare(&f, "x", "yolo", &table("orphan", "the orphan report", ""));
    // The table is taken out of the file by hand: at the next start the
    // job is disabled, still listed.
    drop(start(&f));
    declare(&f, "lead", "yolo", "");
    let hub = start(&f);
    assert!(!job(&hub, "lead/daily").enabled);

    // Enabling it would hold in the database alone, until the next start:
    // refused, and nothing changes.
    let refused = hub.set_cron_job_enabled("lead/daily", true).unwrap_err();
    assert!(
        refused.to_string().contains("no longer in the file"),
        "{refused}"
    );
    assert!(!job(&hub, "lead/daily").enabled);
    assert!(declared(&f).is_empty());
    // Disabling it again is harmless, and it can be removed.
    hub.set_cron_job_enabled("lead/daily", false).unwrap();
    hub.remove_cron_job("lead/daily").unwrap();

    // The bot of the other job is retired: its job is removed all the same.
    std::fs::remove_file(f.team.global.join("bots/x.toml")).unwrap();
    hub.remove_cron_job("x/orphan").unwrap();
    assert!(hub.cronjobs().unwrap().is_empty());
    // A job nobody knows is still an error.
    assert!(hub.remove_cron_job("x/orphan").is_err());
}

#[tokio::test(start_paused = true)]
async fn the_conversation_of_a_run_can_be_deleted_while_it_goes() {
    let _alone = ALONE.lock().await;
    let tables = table("daily", "the daily report", "");
    let f = prepared("cron-delete-running", "yolo", &tables);
    let hub = start(&f);
    let (_held, gate) = held();
    f.script.on("lead", gate, Reply::Text("never said"));
    let ticket = hub.run_cron("lead/daily").await.unwrap();
    wait_for(|| f.script.requests("lead").pop()).await;

    // The monitor of the ticket does not keep the conversation open: the
    // human deletes it while the bot still works.
    hub.delete_conversation(ticket.conversation).await.unwrap();
    assert!(hub.conversations().unwrap().is_empty());
    assert_eq!(job(&hub, "lead/daily").conversation, None);
    // The next run gets a conversation of its own again (the number may be
    // the same: SQLite gives a freed number again).
    let next = hub.run_cron("lead/daily").await.unwrap();
    let created = hub.conversations().unwrap();
    assert_eq!(created.len(), 1);
    assert_eq!(created[0].id, next.conversation);
    assert_eq!(created[0].title, "cron: daily");
    let done = over(&hub, &next).await;
    assert_eq!(done.result.as_deref(), Some("ok"));
}

#[tokio::test(start_paused = true)]
async fn a_run_read_by_a_turn_under_way_ends_with_its_answer() {
    let _alone = ALONE.lock().await;
    let tables = table("daily", "the daily report", SHARED);
    let f = prepared("cron-absorbed", "yolo", &tables);
    std::fs::write(f.folder.join("note.txt"), "the numbers").unwrap();
    let shared = f.store.create_conversation("lead", None).unwrap().id;
    f.store.rename(shared, "team log").unwrap();
    let hub = start(&f);
    // The human asks something; the bot reads a file before answering.
    let (held, gate) = held();
    f.script
        .on("lead", gate, Reply::Calls(vec![read("note.txt")]));
    f.script.text("lead", "the report");
    let _window = hub.open(shared).unwrap();
    hub.send(shared, "look at the note".into(), None)
        .await
        .unwrap();
    wait_for(|| f.script.requests("lead").pop()).await;

    // The time of the job comes meanwhile: its prompt is read by that turn,
    // beside the result of the call.
    let ticket = hub.run_cron("lead/daily").await.unwrap();
    held.add_permits(1);
    let done = over(&hub, &ticket).await;
    assert_eq!(done.result.as_deref(), Some("the report"));
    assert_eq!(done.is_error, Some(false));
    let requests = f.script.requests("lead");
    assert_eq!(requests.len(), 2, "{requests:#?}");
    let last = texts(&requests[1].messages);
    assert!(
        last.iter().any(|t| t.contains("the daily report")),
        "{last:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn stopping_the_ticket_of_a_run_cuts_its_turn() {
    let _alone = ALONE.lock().await;
    let tables = table("daily", "the daily report", "");
    let f = prepared("cron-stop", "yolo", &tables);
    let hub = start(&f);
    let (held, gate) = held();
    f.script.on("lead", gate, Reply::Text("never said"));
    let ticket = hub.run_cron("lead/daily").await.unwrap();
    wait_for(|| f.script.requests("lead").pop()).await;

    // Stopped by the human: the ticket, and the turn of its run in the
    // conversation of the job.
    let stopped = hub.stop_task(ticket.conversation, ticket.id).unwrap();
    assert_eq!(stopped.state, TaskState::Stopped);
    settle().await;
    held.add_permits(1);
    settle().await;
    let kept = texts(&saved(&f, ticket.conversation));
    assert!(!kept.iter().any(|t| t == "never said"), "{kept:?}");
    // The conversation is free: the next run goes as any other.
    let next = hub.run_cron("lead/daily").await.unwrap();
    let done = over(&hub, &next).await;
    assert_eq!(done.result.as_deref(), Some("ok"));
    assert_eq!(f.script.requests("lead").len(), 2);
}

#[tokio::test(start_paused = true)]
async fn stopping_a_run_in_a_shared_conversation_leaves_the_turn_alone() {
    let _alone = ALONE.lock().await;
    let tables = table("daily", "the daily report", SHARED);
    let f = prepared("cron-stop-shared", "yolo", &tables);
    let shared = f.store.create_conversation("lead", None).unwrap().id;
    f.store.rename(shared, "team log").unwrap();
    let hub = start(&f);
    let (held, gate) = held();
    f.script.on("lead", gate, Reply::Text("the report"));
    let ticket = hub.run_cron("lead/daily").await.unwrap();
    wait_for(|| f.script.requests("lead").pop()).await;

    // The turn may be the human's: only the ticket stops.
    hub.stop_task(shared, ticket.id).unwrap();
    held.add_permits(1);
    wait_for(|| {
        let kept = texts(&saved(&f, shared));
        kept.iter().any(|t| t == "the report").then_some(())
    })
    .await;
    let listed = tickets(&hub, shared);
    assert_eq!(listed[0].state, TaskState::Stopped);
}

/// A job runs again on time: its prompt must not come back with a later turn.
#[tokio::test(start_paused = true)]
async fn the_prompt_of_a_run_that_failed_is_not_said_again() {
    let _alone = ALONE.lock().await;
    let f = prepared("cron-failed", "yolo", &table("audit", "the audit", ""));
    let hub = start(&f);
    f.script.on("lead", Gate::Open, Reply::Fail);
    let run = hub.run_cron("lead/audit").await.unwrap();
    over(&hub, &run).await;
    let mut window = hub.open(run.conversation).unwrap();
    hub.send(run.conversation, "hello".into(), None)
        .await
        .unwrap();
    while !window.events.recv().await.unwrap().ends_turn() {}
    let last = f.script.requests("lead").pop().unwrap();
    let read: Vec<String> = last.messages.iter().map(|m| m.plain_text()).collect();
    assert_eq!(read, ["hello"]);
}

/// What the bot said before its turn failed is not the answer of the run: its
/// card must say that it failed, and why.
#[tokio::test(start_paused = true)]
async fn a_run_whose_turn_fails_after_a_first_word_says_so() {
    let _alone = ALONE.lock().await;
    let f = prepared("cron-half", "yolo", &table("audit", "the audit", ""));
    std::fs::write(f.folder.join("note.txt"), "the numbers").unwrap();
    let hub = start(&f);
    let look = Reply::ImitatedThen("let me look", vec![read("note.txt")]);
    f.script.on("lead", Gate::Open, look);
    f.script.on("lead", Gate::Open, Reply::Fail);
    let run = hub.run_cron("lead/audit").await.unwrap();
    let ended = over(&hub, &run).await;
    let said = ended.result.unwrap();
    assert_eq!(ended.is_error, Some(true), "{said}");
    assert!(said.contains("broken"), "{said}");
}

/// In a conversation it shares, a run answers for its own turn, not for the one
/// of the human that fails after it.
#[tokio::test(start_paused = true)]
async fn a_run_does_not_answer_for_the_turn_that_fails_after_it() {
    let _alone = ALONE.lock().await;
    let tables = table("daily", "the daily report", SHARED);
    let f = prepared("cron-later-failure", "yolo", &tables);
    let shared = f.store.create_conversation("lead", None).unwrap().id;
    f.store.rename(shared, "team log").unwrap();
    let hub = start(&f);
    let (held, gate) = held();
    f.script.on("lead", gate, Reply::Text("the report"));
    f.script.on("lead", Gate::Open, Reply::Fail);
    let run = hub.run_cron("lead/daily").await.unwrap();
    wait_for(|| f.script.requests("lead").pop()).await;
    // Written while the run goes: it takes the next turn, which fails.
    hub.send(shared, "hello".into(), None).await.unwrap();
    held.add_permits(1);
    let ended = over(&hub, &run).await;
    assert_eq!(f.script.requests("lead").len(), 2);
    assert_eq!(ended.result.as_deref(), Some("the report"));
    assert_eq!(ended.is_error, Some(false));
}

/// Likewise when the human stops it: a first word is not the answer.
#[tokio::test(start_paused = true)]
async fn a_run_stopped_after_a_first_word_says_so() {
    let _alone = ALONE.lock().await;
    let f = prepared("cron-stopped", "yolo", &table("audit", "the audit", ""));
    std::fs::write(f.folder.join("note.txt"), "the numbers").unwrap();
    let hub = start(&f);
    let look = Reply::ImitatedThen("let me look", vec![read("note.txt")]);
    f.script.on("lead", Gate::Open, look);
    let (_held, gate) = held();
    f.script.on("lead", gate, Reply::Text("the report"));
    let run = hub.run_cron("lead/audit").await.unwrap();
    wait_for(|| f.script.requests("lead").get(1).cloned()).await;
    let conversation = job(&hub, "lead/audit").conversation.unwrap();
    hub.cancel(conversation).await.unwrap();
    let ended = over(&hub, &run).await;
    assert_eq!(ended.is_error, Some(true), "{ended:?}");
}

/// What comes due while an update is put in place is left to the next server.
#[tokio::test(start_paused = true)]
async fn a_job_due_during_an_update_is_not_used_up() {
    let _alone = ALONE.lock().await;
    let f = prepared("cron-update", "yolo", &table("audit", "the audit", ""));
    let hub = start(&f);
    let due = now() - 60;
    f.store
        .set_cronjob_next_run("lead/audit", Some(due))
        .unwrap();
    let _updating = hub.close().unwrap();
    assert_eq!(hub.run_due_crons().await.unwrap(), 0);
    let kept = job(&hub, "lead/audit");
    assert_eq!((kept.next_run, kept.missed_run), (Some(due), None));
}
