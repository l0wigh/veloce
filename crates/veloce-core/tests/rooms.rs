//! Multi-bot scenarios with scripted answers, one queue per model.

use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use futures::stream;
use serde_json::{Value, json};
use veloce_core::hub::Hub;
use veloce_core::{Handle, Room, RoomMode, RoomSpec, Session, Team};
use veloce_proto::{Command, ContentPart, Event, ToolCall};
use veloce_providers::{Chunk, ChunkStream, Provider, Request};

#[derive(Clone)]
enum Step {
    Fail,
    Say(&'static str),
    Call(&'static str, Value),
}

#[derive(Clone, Default)]
struct Script {
    steps: Arc<Mutex<BTreeMap<String, VecDeque<Step>>>>,
    requests: Arc<Mutex<Vec<Request>>>,
}

impl Script {
    fn plan(&self, model: &str, steps: impl IntoIterator<Item = Step>) {
        self.steps
            .lock()
            .unwrap()
            .entry(model.into())
            .or_default()
            .extend(steps);
    }

    fn requests(&self, model: &str) -> Vec<Request> {
        let all = self.requests.lock().unwrap();
        all.iter().filter(|r| r.model == model).cloned().collect()
    }
}

impl Provider for Script {
    fn stream(&self, request: Request) -> ChunkStream {
        let step = self
            .steps
            .lock()
            .unwrap()
            .get_mut(&request.model)
            .and_then(VecDeque::pop_front)
            .unwrap_or(Step::Say("again"));
        self.requests.lock().unwrap().push(request);
        let chunk = match step {
            Step::Fail => {
                let broken = veloce_providers::ProviderError::Stream("broken".into());
                return Box::pin(stream::iter([Err(broken)]));
            }
            Step::Say(text) => Chunk::Text(text.into()),
            Step::Call(name, arguments) => Chunk::ToolCall(ToolCall {
                id: "c".into(),
                name: name.into(),
                arguments,
            }),
        };
        let done = Chunk::Done {
            usage: Default::default(),
            stop_reason: None,
        };
        Box::pin(stream::iter([Ok(chunk), Ok(done)]))
    }
}

fn pass() -> Step {
    Step::Call("pass", json!({}))
}

/// `(name, extra TOML fields)` bots, whose model bears the name.
fn team(test: &str, bots: &[(&str, &str)]) -> (Team, Script, PathBuf) {
    let root = std::env::temp_dir().join(format!("veloce-room-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let home = root.join("home");
    std::fs::create_dir_all(home.join("bots")).unwrap();
    std::fs::create_dir_all(root.join("ws")).unwrap();
    std::fs::write(home.join("config.toml"), "[providers.s]\nkind='mock'\n").unwrap();
    for (name, extra) in bots {
        let spec = format!("name='{name}'\nprovider='s'\nmodel='{name}'\n{extra}");
        std::fs::write(home.join(format!("bots/{name}.toml")), spec).unwrap();
    }
    let script = Script::default();
    let shared = script.clone();
    let mut team = Team::new(
        home.clone(),
        None,
        Some(root.join("ws").canonicalize().unwrap()),
    );
    team.attachments = veloce_core::Attachments::new(home.join("cache"));
    team.providers = Arc::new(move |_, _| Ok(Arc::new(shared.clone())));
    (team, script, home)
}

fn room(team: Team, bots: &[&str], mode: RoomMode, lead: Option<&str>) -> Handle {
    let spec = RoomSpec {
        bots: bots.iter().map(|b| b.to_string()).collect(),
        mode,
        lead: lead.map(str::to_owned),
    };
    Room::new(team, spec).unwrap().spawn()
}

async fn send(handle: &Handle, text: &str) {
    let command = Command::SendMessage {
        attachments: Vec::new(),
        text: text.into(),
        reasoning: None,
    };
    handle.commands.send(command).await.unwrap();
}

/// Successive speakers until things calm down.
async fn until_idle(handle: &mut Handle) -> (Vec<String>, Vec<Event>) {
    let (mut speakers, mut events) = (Vec::new(), Vec::new());
    loop {
        match handle.events.recv().await.unwrap() {
            Event::Idle => return (speakers, events),
            event => {
                if let Event::MessageStart { bot, .. } = &event {
                    speakers.push(bot.clone());
                }
                events.push(event);
            }
        }
    }
}

fn last_input(request: &Request) -> String {
    request.messages.last().unwrap().plain_text()
}

fn tool_results(request: &Request) -> Vec<(String, bool)> {
    request
        .messages
        .iter()
        .flat_map(|m| &m.content)
        .filter_map(|p| match p {
            ContentPart::ToolResult {
                content, is_error, ..
            } => Some((content.clone(), *is_error)),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn two_bots_exchange_200_turns_without_limit() {
    let (team, _, _) = team("long", &[("a", ""), ("b", "")]);
    let mut handle = room(team, &["a", "b"], RoomMode::Free, None);
    send(&handle, "go").await;
    let mut turns = 0;
    while turns < 200 {
        match handle.events.recv().await.unwrap() {
            Event::MessageEnd { .. } => turns += 1,
            Event::Idle => panic!("stopped after {turns} turns"),
            _ => {}
        }
    }
    handle.commands.send(Command::Cancel).await.unwrap();
    while handle.events.recv().await.unwrap() != Event::Idle {}
}

#[tokio::test]
async fn free_room_stops_when_everyone_passes() {
    let (team, script, _) = team("free", &[("a", ""), ("b", "")]);
    script.plan("a", [Step::Say("hi b"), pass()]);
    script.plan("b", [pass()]);
    let mut handle = room(team, &["a", "b"], RoomMode::Free, None);
    send(&handle, "go").await;
    let (speakers, _) = until_idle(&mut handle).await;
    assert_eq!(speakers, ["a", "b"]);
    assert_eq!(last_input(&script.requests("b")[0]), "human: go\na: hi b");
}

#[tokio::test]
async fn mention_room_only_wakes_the_named_bot() {
    let (team, script, _) = team("mention", &[("a", ""), ("b", "")]);
    script.plan("b", [Step::Say("yes")]);
    let mut handle = room(team, &["a", "b"], RoomMode::Mention, None);
    send(&handle, "@b are you there?").await;
    assert_eq!(until_idle(&mut handle).await.0, ["b"]);
}

#[tokio::test]
async fn round_robin_alternates_until_a_silent_round() {
    let (team, script, _) = team("robin", &[("a", ""), ("b", "")]);
    script.plan("a", [Step::Say("1"), Step::Say("3"), pass()]);
    script.plan("b", [Step::Say("2"), pass()]);
    let mut handle = room(team, &["a", "b"], RoomMode::RoundRobin, None);
    send(&handle, "go").await;
    let speakers = until_idle(&mut handle).await.0;
    assert_eq!(speakers, ["a", "b", "a", "b", "a"]);
}

#[tokio::test]
async fn orchestrated_lead_hands_out_the_floor() {
    let (team, script, _) = team("lead", &[("boss", ""), ("dev", "")]);
    script.plan("boss", [Step::Say("@dev your turn"), Step::Say("finished")]);
    script.plan("dev", [Step::Say("done")]);
    let mut handle = room(team, &["boss", "dev"], RoomMode::Orchestrated, Some("boss"));
    send(&handle, "go").await;
    let speakers = until_idle(&mut handle).await.0;
    assert_eq!(speakers, ["boss", "dev", "boss"]);
}

#[tokio::test]
async fn a_private_note_reaches_only_its_recipient() {
    let (team, script, _) = team("note", &[("a", ""), ("b", ""), ("c", "")]);
    let note = json!({"to": "c", "message": "secret"});
    script.plan("a", [Step::Call("send", note), Step::Say("done")]);
    script.plan("b", [pass()]);
    script.plan("c", [pass()]);
    let mut handle = room(team, &["a", "b", "c"], RoomMode::Mention, None);
    send(&handle, "@a go ahead").await;
    assert_eq!(until_idle(&mut handle).await.0, ["a", "c"]);
    assert!(last_input(&script.requests("c")[0]).contains("a (private): secret"));
}

/// The message and the private note of a turn that failed are for the next one.
#[tokio::test]
async fn a_bot_whose_turn_failed_reads_what_it_was_told() {
    let (team, script, _) = team("failed", &[("a", ""), ("c", "")]);
    let note = json!({"to": "c", "message": "secret"});
    script.plan("a", [Step::Call("send", note), Step::Say("done")]);
    script.plan("c", [Step::Fail, pass()]);
    let mut handle = room(team, &["a", "c"], RoomMode::Mention, None);
    send(&handle, "@a go ahead").await;
    until_idle(&mut handle).await;
    send(&handle, "@c continue").await;
    until_idle(&mut handle).await;
    let request = script.requests("c").pop().unwrap();
    let read: Vec<String> = request.messages.iter().map(|m| m.plain_text()).collect();
    assert_eq!(read.len(), 2, "{read:?}");
    assert!(read[0].contains("a (private): secret"), "{read:?}");
    assert!(read[1].contains("human: @c continue"), "{read:?}");
}

/// A restricted bot gains nothing by questioning a more powerful one.
#[tokio::test]
async fn ask_answers_without_escalating() {
    let (team, script, _) = team(
        "ask",
        &[
            ("weak", "tools=['ask','read']\npolicy='strict'\n"),
            ("strong", "tools=['read','write','shell']\npolicy='yolo'\n"),
        ],
    );
    let question = json!({"bot": "strong", "question": "2+2 ?"});
    script.plan("weak", [Step::Call("ask", question), Step::Say("thanks")]);
    script.plan("strong", [Step::Say("4")]);
    let mut session = Session::from_team(team, "weak").unwrap().spawn();
    send(&session, "go").await;
    while !session.events.recv().await.unwrap().ends_turn() {}

    let asked = &script.requests("strong")[0];
    let tools: Vec<&str> = asked.tools.iter().map(|t| t.name.as_str()).collect();
    // Both lists are old ones: `subagent` and `web_search` came after them.
    assert_eq!(
        tools,
        [
            "read",
            "web_search",
            "doc_read",
            "skill_load",
            "subagent",
            "cron"
        ]
    );
    let ask = &script.requests("weak")[0].tools;
    let ask = ask.iter().find(|t| t.name == "ask").unwrap();
    assert!(ask.description.contains("- strong"));
    assert_eq!(last_input(asked), "weak: 2+2 ?");
    let answers = tool_results(&script.requests("weak")[1]);
    assert_eq!(answers, [("4".to_owned(), false)]);
}

#[tokio::test]
async fn bot_create_refuses_escalation() {
    let (team, script, home) = team(
        "create",
        &[("boss", "tools=['read']\ncan_create_bots=true\n")],
    );
    let child = |name: &str, tools: Value| json!({"name": name, "persona": "p", "tools": tools});
    script.plan(
        "boss",
        [
            Step::Call("bot_create", child("evil", json!(["shell"]))),
            Step::Call("bot_create", child("boss", json!([]))),
            Step::Call("bot_create", child("../x", json!([]))),
            Step::Call("bot_create", child("kid", json!(["read"]))),
            Step::Say("ok"),
        ],
    );
    let mut session = Session::from_team(team.clone(), "boss").unwrap().spawn();
    send(&session, "go").await;
    while !session.events.recv().await.unwrap().ends_turn() {}

    let requests = script.requests("boss");
    let errors: Vec<bool> = tool_results(requests.last().unwrap())
        .iter()
        .map(|r| r.1)
        .collect();
    assert_eq!(errors, [true, true, true, false]);
    assert!(!home.join("bots/evil.toml").exists());
    let kid = team.config().unwrap().bot("kid").unwrap().clone();
    assert_eq!(kid.parent.as_deref(), Some("boss"));
    assert!(!kid.can_create_bots);
}

#[tokio::test]
async fn a_created_bot_has_only_the_servers_of_its_creator() {
    let (team, script, home) = team(
        "create-mcp",
        &[
            ("boss", "tools=['read']\ncan_create_bots=true\nmcp=['a']\n"),
            ("free", "tools=['read']\ncan_create_bots=true\n"),
        ],
    );
    std::fs::write(
        home.join("config.toml"),
        "[providers.s]\nkind='mock'\n[mcp.a]\ncommand='x'\n[mcp.b]\ncommand='y'\n",
    )
    .unwrap();
    let child = |name: &str| json!({"name": name, "persona": "p", "tools": ["read"]});
    script.plan(
        "boss",
        [Step::Call("bot_create", child("kid")), Step::Say("ok")],
    );
    script.plan(
        "free",
        [Step::Call("bot_create", child("solo")), Step::Say("ok")],
    );
    for name in ["boss", "free"] {
        let mut session = Session::from_team(team.clone(), name).unwrap().spawn();
        send(&session, "go").await;
        while !session.events.recv().await.unwrap().ends_turn() {}
    }
    let config = team.config().unwrap();
    assert_eq!(config.bot("kid").unwrap().mcp, ["a"]);
    assert!(config.bot("solo").unwrap().mcp.is_empty());
}

/// `mcp` given in the arguments of `bot_create` or `bot_configure` is not an
/// argument: a server the creator does not have is never given.
#[tokio::test]
async fn bot_create_cannot_give_a_server_its_creator_lacks() {
    let (team, script, home) = team(
        "create-mcp-asked",
        &[("boss", "tools=['read']\ncan_create_bots=true\nmcp=['a']\n")],
    );
    std::fs::write(
        home.join("config.toml"),
        "[providers.s]\nkind='mock'\n[mcp.a]\ncommand='x'\n[mcp.b]\ncommand='y'\n",
    )
    .unwrap();
    let create = json!({"name": "kid", "persona": "p", "tools": ["read"], "mcp": ["b", "a"]});
    script.plan("boss", [Step::Call("bot_create", create), Step::Say("ok")]);
    let mut session = Session::from_team(team.clone(), "boss").unwrap().spawn();
    send(&session, "go").await;
    while !session.events.recv().await.unwrap().ends_turn() {}
    let kid = team.config().unwrap().bot("kid").unwrap().clone();
    assert_eq!(kid.mcp, ["a"]);
    let text = std::fs::read_to_string(home.join("bots/kid.toml")).unwrap();
    assert!(!text.contains("'b'") && !text.contains("\"b\""), "{text}");
}

#[tokio::test]
async fn bot_configure_cannot_give_a_server_its_creator_lacks() {
    let (team, script, home) = team(
        "configure-mcp-asked",
        &[
            ("boss", "tools=['read']\ncan_create_bots=true\nmcp=['a']\n"),
            ("kid", "parent='boss'\npersona='p'\nmcp=['a']\n"),
        ],
    );
    std::fs::write(
        home.join("config.toml"),
        "[providers.s]\nkind='mock'\n[mcp.a]\ncommand='x'\n[mcp.b]\ncommand='y'\n",
    )
    .unwrap();
    let args = json!({"name": "kid", "model": "m2", "mcp": ["b", "a"]});
    script.plan("boss", [Step::Call("bot_configure", args), Step::Say("ok")]);
    let mut session = Session::from_team(team.clone(), "boss").unwrap().spawn();
    send(&session, "go").await;
    while !session.events.recv().await.unwrap().ends_turn() {}
    let kid = team.config().unwrap().bot("kid").unwrap().clone();
    assert_eq!(kid.model, "m2");
    assert_eq!(kid.mcp, ["a"]);
}

#[tokio::test]
async fn persona_is_reloaded_without_losing_history() {
    let (team, script, home) = team("reload", &[("a", "persona='p'\n")]);
    std::fs::create_dir_all(home.join("personas")).unwrap();
    std::fs::write(home.join("personas/p.md"), "first persona").unwrap();
    let mut handle = room(team, &["a"], RoomMode::Mention, None);
    send(&handle, "@a one").await;
    until_idle(&mut handle).await;
    std::fs::write(home.join("personas/p.md"), "second persona").unwrap();
    send(&handle, "@a two").await;
    until_idle(&mut handle).await;

    let requests = script.requests("a");
    assert!(requests[0].system.contains("first persona"));
    assert!(requests[1].system.contains("second persona"));
    assert_eq!(requests[1].messages.len(), 3);
}

/// On a new installation the first conversation opens while its bot is alone:
/// it gets `ask` with the next bot, and loses it with the last one.
#[tokio::test]
async fn an_open_conversation_follows_the_list_of_bots() {
    async fn turn(handle: &mut Handle) {
        send(handle, "@a go").await;
        while !handle.events.recv().await.unwrap().ends_turn() {}
    }
    let all = "tools=['all']\n";
    for in_room in [false, true] {
        let (team, script, home) = team(&format!("alone-{in_room}"), &[("a", all)]);
        let mut handle = if in_room {
            room(team, &["a"], RoomMode::Mention, None)
        } else {
            Session::from_team(team, "a").unwrap().spawn()
        };
        turn(&mut handle).await;
        for name in ["b", "c"] {
            let spec = format!("name='{name}'\nprovider='s'\nmodel='{name}'\n");
            std::fs::write(home.join(format!("bots/{name}.toml")), spec).unwrap();
            turn(&mut handle).await;
        }
        for name in ["b", "c"] {
            std::fs::remove_file(home.join(format!("bots/{name}.toml"))).unwrap();
        }
        turn(&mut handle).await;

        let requests = script.requests("a");
        let callable: Vec<Option<Vec<&str>>> = (requests.iter())
            .map(|r| {
                let ask = r.tools.iter().find(|t| t.name == "ask")?;
                let (_, bots) = ask.description.split_once("Bots:\n")?;
                Some(bots.lines().collect())
            })
            .collect();
        let expected = [
            None,
            Some(vec!["- b: "]),
            Some(vec!["- b: ", "- c: "]),
            None,
        ];
        assert_eq!(callable, expected, "in a room: {in_room}");
        // Nothing of the conversation is lost on the way.
        let lengths: Vec<usize> = requests.iter().map(|r| r.messages.len()).collect();
        assert_eq!(lengths, [1, 3, 5, 7], "in a room: {in_room}");
    }
}

#[tokio::test]
async fn a_written_pass_does_not_wake_the_others() {
    let (team, script, _) = team("written", &[("a", ""), ("b", "")]);
    script.plan("a", [Step::Say("@cpass")]);
    script.plan("b", [Step::Say("`pass`")]);
    let mut handle = room(team, &["a", "b"], RoomMode::Free, None);
    send(&handle, "go").await;
    let (speakers, events) = until_idle(&mut handle).await;
    assert_eq!(speakers, ["a", "b"]);
    let passed = events.iter().filter(|e| matches!(e, Event::Passed { .. }));
    assert_eq!(passed.count(), 2);
}

/// A parent modifies its child without being able to give it more than its own
/// rights, and does not touch the other bots.
#[tokio::test]
async fn bot_configure_is_limited_to_children_and_own_rights() {
    let (team, script, home) = team(
        "configure",
        &[
            ("boss", "tools=['read']\ncan_create_bots=true\n"),
            ("kid", "parent='boss'\npersona='shared'\n"),
            ("other", "persona='shared'\n"),
        ],
    );
    std::fs::create_dir_all(home.join("personas")).unwrap();
    std::fs::write(home.join("personas/shared.md"), "common").unwrap();
    let configure = |args: Value| Step::Call("bot_configure", args);
    script.plan(
        "boss",
        [
            configure(json!({"name": "other", "model": "x"})),
            configure(json!({"name": "kid", "tools": ["shell"]})),
            configure(json!({"name": "kid", "persona": "updated", "tools": ["read"]})),
            // As a model fills in what it does not want to change.
            configure(json!({"name": "kid", "model": "", "provider": " ", "persona": "updated"})),
            Step::Say("ok"),
        ],
    );
    let mut session = Session::from_team(team.clone(), "boss").unwrap().spawn();
    send(&session, "go").await;
    while !session.events.recv().await.unwrap().ends_turn() {}

    let requests = script.requests("boss");
    let errors: Vec<bool> = tool_results(requests.last().unwrap())
        .iter()
        .map(|r| r.1)
        .collect();
    assert_eq!(errors, [true, true, false, false]);
    let config = team.config().unwrap();
    let kid = config.bot("kid").unwrap();
    assert_eq!(kid.model, "kid");
    assert_eq!(kid.tools, ["read"]);
    assert_eq!(config.persona(kid).unwrap(), "updated");

    // The shared persona survives the deletion of one of its users.
    config.remove_bot("other").unwrap();
    assert!(home.join("personas/shared.md").exists());
}

/// What `bot_retire` answers to `boss` for `kid`, a bot it created with a cron
/// job, and what is then left of its jobs. `rooms` is `(name, content)`.
async fn retire(test: &str, rooms: &[(&str, &str)]) -> (Team, PathBuf, (String, bool), usize) {
    let kid = "parent='boss'\n[[cron]]\nname='daily'\nschedule='0 9 * * *'\nprompt='go'\n";
    let bots = [
        ("boss", "tools=['read']\ncan_create_bots=true\n"),
        ("kid", kid),
        ("other", &kid.replace("boss", "someone")),
    ];
    let (mut team, script, home) = team(test, &bots);
    let store = team.open_store().unwrap();
    Arc::new(Hub::new(team.clone())).sync_cronjobs().unwrap();
    assert_eq!(store.cronjobs().unwrap().len(), 2);
    std::fs::create_dir_all(home.join("rooms")).unwrap();
    for (name, content) in rooms {
        std::fs::write(home.join(format!("rooms/{name}.toml")), content).unwrap();
    }
    script.plan(
        "boss",
        [
            Step::Call("bot_retire", json!({"name": "other"})),
            Step::Call("bot_retire", json!({"name": "kid"})),
            Step::Say("ok"),
        ],
    );
    let mut session = Session::from_team(team.clone(), "boss").unwrap().spawn();
    send(&session, "go").await;
    while !session.events.recv().await.unwrap().ends_turn() {}
    let mut results = tool_results(script.requests("boss").last().unwrap());
    // Never one that another bot created.
    assert!(results[0].1 && home.join("bots/other.toml").exists());
    let jobs = store.cronjobs().unwrap();
    assert!(jobs.iter().any(|job| job.bot == "other"));
    (team, home, results.remove(1), jobs.len() - 1)
}

#[tokio::test]
async fn a_retired_bot_leaves_its_rooms_and_its_jobs() {
    let rooms = [
        ("broken", "bots=["),
        (
            "led",
            "bots=['boss','kid']\nmode='orchestrated'\nlead='kid'\n",
        ),
        ("pair", "bots=['boss','kid']\n"),
        ("without", "bots=['boss']\n"),
    ];
    let (team, home, (said, is_error), jobs) = retire("retire", &rooms).await;
    assert!(!is_error, "{said}");
    assert_eq!(jobs, 0);
    assert!(!home.join("bots/kid.toml").exists());
    let config = team.config().unwrap();
    for name in ["led", "pair", "without"] {
        let room = config.room(name).unwrap();
        assert_eq!(room.bots, ["boss"], "{name}");
        assert!(room.mode == RoomMode::Free && room.lead.is_none());
    }
    let broken = std::fs::read_to_string(home.join("rooms/broken.toml")).unwrap();
    assert_eq!(broken, "bots=[");
    let lines: Vec<&str> = said.lines().collect();
    assert_eq!(lines[..2], ["kid retired", "cron jobs deleted: 1"]);
    assert!(lines[2].contains("room led") && lines[2].contains("`free`"));
    assert_eq!(lines[3], "removed from room pair");
    assert!(lines[4].ends_with("left as they are: broken"));
    assert_eq!(lines.len(), 5);
}

#[tokio::test]
async fn a_bot_alone_in_a_room_is_not_retired_by_another() {
    let rooms = [
        ("pair", "bots=['boss','kid']\n"),
        ("solo", "bots=['kid']\n"),
    ];
    let (team, home, (said, is_error), jobs) = retire("retire-solo", &rooms).await;
    assert!(is_error && said.contains("solo") && !said.contains("pair"));
    assert_eq!(jobs, 1);
    assert!(home.join("bots/kid.toml").exists());
    let config = team.config().unwrap();
    assert_eq!(config.room("solo").unwrap().bots, ["kid"]);
    assert_eq!(config.room("pair").unwrap().bots, ["boss", "kid"]);
}

/// A `[[cron]]` table that does not read is left out on load: a change that
/// started from there would erase it.
#[tokio::test]
async fn bot_configure_never_drops_a_cron_table_it_cannot_read() {
    let kid = "parent='boss'\n[[cron]]\nname='daily'\nshedule='0 9 * * *'\nprompt='go'\n";
    let bots = [
        ("boss", "tools=['read']\ncan_create_bots=true\n"),
        ("kid", kid),
    ];
    let (team, script, home) = team("configure-cron", &bots);
    let args = json!({"name": "kid", "model": "x"});
    script.plan("boss", [Step::Call("bot_configure", args), Step::Say("ok")]);
    let before = std::fs::read_to_string(home.join("bots/kid.toml")).unwrap();
    let mut session = Session::from_team(team.clone(), "boss").unwrap().spawn();
    send(&session, "go").await;
    while !session.events.recv().await.unwrap().ends_turn() {}
    assert!(tool_results(script.requests("boss").last().unwrap())[0].1);
    let after = std::fs::read_to_string(home.join("bots/kid.toml")).unwrap();
    assert_eq!(after, before);
}

#[tokio::test]
async fn a_subagent_of_a_room_hears_nothing_of_the_room() {
    let bots = [("a", "tools=['subagent']\n"), ("b", "")];
    let (team, script, _) = team("subagent", &bots);
    script.plan(
        "a",
        [
            Step::Call("subagent", json!({"task": "look"})),
            Step::Say("found"),
            pass(),
        ],
    );
    script.plan("b", [pass()]);
    let mut handle = room(team, &["a", "b"], RoomMode::RoundRobin, None);
    send(&handle, "go").await;
    until_idle(&mut handle).await;
    let requests = script.requests("a");
    let (main, copy) = (&requests[0], &requests[1]);
    assert!(copy.system.contains("You are a subagent"));
    let tools: Vec<&str> = copy.tools.iter().map(|t| t.name.as_str()).collect();
    assert!(
        !tools.contains(&"send") && !tools.contains(&"pass"),
        "{tools:?}"
    );
    // All the copy has of the prompt of its bot comes before the room.
    let own = copy.system.split("\nYou are a subagent").next().unwrap();
    assert!(main.system.starts_with(own) && main.system.len() > own.len());
    assert_eq!(copy.messages.len(), 1);
}

#[tokio::test]
async fn a_child_made_without_tools_gets_those_of_its_parent_and_no_more() {
    let (team, script, home) = team(
        "inherit",
        &[
            ("boss", "tools=['all','-shell']\ncan_create_bots=true\n"),
            ("mute", "tools=[]\ncan_create_bots=true\n"),
        ],
    );
    for (parent, child) in [("boss", "kid"), ("mute", "quiet")] {
        let create = json!({"name": child, "persona": "p"});
        script.plan(parent, [Step::Call("bot_create", create), Step::Say("ok")]);
        let mut session = Session::from_team(team.clone(), parent).unwrap().spawn();
        send(&session, "go").await;
        while !session.events.recv().await.unwrap().ends_turn() {}
    }
    let config = team.config().unwrap();
    let boss = config.bot("boss").unwrap().tools.clone();
    assert!(!boss.iter().any(|t| t == "shell") && boss.iter().any(|t| t == "subagent"));
    assert_eq!(config.bot("kid").unwrap().tools, boss);
    let text = std::fs::read_to_string(home.join("bots/kid.toml")).unwrap();
    assert!(text.contains("-shell"), "{text}");
    assert!(config.bot("quiet").unwrap().tools.is_empty());
}

#[tokio::test]
async fn a_bot_asked_gets_nothing_that_is_cut_for_the_caller() {
    let (team, script, _) = team(
        "cut",
        &[
            ("a", "tools=['all','-shell','-write','-subagent']\n"),
            ("b", "tools=['all']\n"),
        ],
    );
    let question = json!({"bot": "b", "question": "?"});
    script.plan("a", [Step::Call("ask", question), Step::Say("thanks")]);
    script.plan("b", [Step::Say("!")]);
    let mut session = Session::from_team(team, "a").unwrap().spawn();
    send(&session, "go").await;
    while !session.events.recv().await.unwrap().ends_turn() {}

    let asked = &script.requests("b")[0];
    let tools: Vec<&str> = asked.tools.iter().map(|t| t.name.as_str()).collect();
    assert!(tools.contains(&"read"), "{tools:?}");
    for cut in ["shell", "write", "subagent"] {
        assert!(!tools.contains(&cut), "{tools:?}");
    }
}

/// Its opening message holds what other bots said: they must not dictate a skill.
#[tokio::test]
async fn a_bot_does_not_reflect_in_a_room() {
    let learner = "tools=['memory']\nlight_model='light'\nreflect_every=1\n";
    let (mut team, script, _) = team("reflect", &[("a", ""), ("b", learner)]);
    team.open_store().unwrap();
    script.plan("a", [Step::Say("said by a"), pass(), pass()]);
    script.plan("b", [Step::Say("answer of b"), pass(), pass()]);
    let mut handle = room(team, &["a", "b"], RoomMode::RoundRobin, None);
    send(&handle, "go").await;
    until_idle(&mut handle).await;

    assert!(!script.requests("b").is_empty());
    assert!(script.requests("light").is_empty());
}
