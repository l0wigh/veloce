//! `ask_user`: the series of questions ends the turn, is told to the human,
//! waits in the history, and is answered by `answer_questions`, or left
//! without an answer by a normal message.

mod script;

use std::sync::Arc;
use std::time::Duration;

use script::*;
use serde_json::{Value, json};
use tokio::sync::Semaphore;
use tokio::sync::broadcast::error::TryRecvError;
use veloce_core::hub::{Hub, Notable, Opened};
use veloce_core::questions::{self, Standing};
use veloce_proto::{ContentPart, Event, Message, Reply as Rep, Role};
use veloce_providers::Request;

const SHOWN: &str =
    "Questions shown to the user. Stop here; their answers come as the next message.";

fn lead(f: &Fixture) {
    let spec = "name='lead'\nprovider='s'\nmodel='lead'\npolicy='yolo'\n\
                tools=['ask','subagent','read','write','shell']\n";
    std::fs::write(f.team.global.join("bots/lead.toml"), spec).unwrap();
}

fn series() -> Value {
    json!({"questions": [
        {"title": "Which format?", "header": "Format", "kind": "single",
         "options": [{"label": "CSV", "description": "opens in Excel"}, {"label": "JSON"}],
         "recommended": "CSV"},
        {"title": "Which columns?", "kind": "multi", "options": ["a", "b", "c"], "min": 1, "max": 2},
        {"title": "Overwrite?", "kind": "confirm", "optional": true},
    ]})
}

fn replies() -> Vec<Rep> {
    vec![
        Rep::Choices {
            selected: vec!["CSV".into()],
            other: None,
        },
        Rep::Choices {
            selected: vec!["a".into()],
            other: Some("z".into()),
        },
        Rep::Skipped,
    ]
}

fn ask_user(args: Value) -> (&'static str, Value) {
    ("ask_user", args)
}

fn tools_of(request: &Request) -> Vec<&str> {
    request.tools.iter().map(|t| t.name.as_str()).collect()
}

async fn over(window: &mut Opened) -> Vec<Event> {
    let mut seen = Vec::new();
    loop {
        let next = tokio::time::timeout(Duration::from_secs(60), window.events.recv());
        let event = next.await.expect("stuck").unwrap();
        let end = event.ends_turn();
        seen.push(event);
        if end {
            return seen;
        }
    }
}

async fn turn(hub: &Hub, id: i64, window: &mut Opened, text: &str) -> Vec<Event> {
    hub.send(id, text.into(), None).await.unwrap();
    over(window).await
}

async fn told(
    notices: &mut tokio::sync::broadcast::Receiver<veloce_core::hub::Notice>,
) -> Vec<Notable> {
    tokio::time::sleep(Duration::from_secs(1)).await;
    std::iter::from_fn(|| notices.try_recv().ok())
        .map(|n| n.what)
        .collect()
}

fn call_id(events: &[Event]) -> String {
    events
        .iter()
        .find_map(|e| match e {
            Event::Questions { call_id, .. } => Some(call_id.clone()),
            _ => None,
        })
        .expect("no questions shown")
}

fn results(events: &[Event]) -> Vec<(String, bool)> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::ToolResult {
                content, is_error, ..
            } => Some((content.clone(), *is_error)),
            _ => None,
        })
        .collect()
}

fn history(hub: &Hub, id: i64) -> Vec<Message> {
    hub.open(id).unwrap().history
}

fn awaiting(hub: &Hub, id: i64) -> bool {
    let one = hub.conversation(id).unwrap().awaiting_answer;
    let listed = hub
        .conversations()
        .unwrap()
        .into_iter()
        .find(|c| c.id == id)
        .unwrap()
        .awaiting_answer;
    assert_eq!(one, listed, "the list and the conversation disagree");
    one
}

struct Setup {
    f: Fixture,
    hub: Hub,
    id: i64,
    window: Opened,
}

fn setup(name: &str) -> Setup {
    let f = fixture(name, "yolo");
    lead(&f);
    let folder = f.folder.to_str().unwrap().to_owned();
    let hub = Hub::new(f.team.clone());
    let id = hub.create("lead", Some(&folder)).unwrap().id;
    let window = hub.open(id).unwrap();
    Setup { f, hub, id, window }
}

#[tokio::test(start_paused = true)]
async fn the_series_ends_the_turn_and_waits_for_the_human() {
    let Setup {
        f,
        hub,
        id,
        mut window,
    } = setup("ask-ends");
    let mut notices = hub.notices();
    assert!(!awaiting(&hub, id));
    f.script.calls("lead", vec![ask_user(series())]);
    let events = turn(&hub, id, &mut window, "export the reports").await;

    // Shown to the human, once, with what the server understood.
    let shown: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            Event::Questions { questions, .. } => Some(questions.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(shown.len(), 1, "{events:?}");
    assert_eq!(shown[0].len(), 3);
    assert_eq!(shown[0][0].recommended.as_deref(), Some("CSV"));
    assert!(shown[0][0].other, "free answer on by default");
    assert_eq!(results(&events), [(SHOWN.to_owned(), false)]);
    assert!(matches!(events.last(), Some(Event::MessageEnd { .. })));

    // The model is not called again, nothing starts the bot again.
    tokio::time::sleep(Duration::from_secs(30)).await;
    assert!(matches!(window.events.try_recv(), Err(TryRecvError::Empty)));
    assert_eq!(f.script.requests("lead").len(), 1);
    // Told as questions, which replace the notice of the end of the turn.
    assert_eq!(told(&mut notices).await, [Notable::Questions]);

    // Waiting: in the conversation and in the list, from the history alone.
    assert!(awaiting(&hub, id));
    let h = history(&hub, id);
    let pending = questions::pending(&h).expect("pending");
    assert_eq!(pending.call_id, call_id(&events));
    // And as the database says it.
    assert!(f.store.conversation(id).unwrap().unwrap().awaiting_answer);
}

#[tokio::test(start_paused = true)]
async fn it_is_offered_to_the_bot_of_the_conversation_only() {
    let Setup {
        f,
        hub,
        id,
        mut window,
    } = setup("ask-offered");
    // Offered in both modes.
    f.script.text("lead", "hello");
    turn(&hub, id, &mut window, "hi").await;
    hub.set_plan(id, true).unwrap();
    f.script.text("lead", "hello again");
    turn(&hub, id, &mut window, "hi again").await;
    for request in f.script.requests("lead") {
        assert!(
            tools_of(&request).contains(&"ask_user"),
            "{:?}",
            tools_of(&request)
        );
    }
    hub.set_plan(id, false).unwrap();

    // A bot called on does not have it: for it, the call is of an unknown tool.
    f.script
        .calls("lead", vec![("ask", json!({"bot": "x", "question": "q"}))]);
    f.script.calls("x", vec![ask_user(series())]);
    f.script.text("x", "could not");
    f.script.text("lead", "ok");
    let events = turn(&hub, id, &mut window, "ask x").await;
    let asked = f.script.requests("x");
    assert!(!tools_of(&asked[0]).contains(&"ask_user"));
    let unknown = script::results(&asked[1].messages);
    assert_eq!(unknown.len(), 1);
    assert!(
        unknown[0].1 && unknown[0].0.starts_with("unknown tool"),
        "{unknown:?}"
    );
    assert!(!events.iter().any(|e| matches!(e, Event::Questions { .. })));
    assert!(!awaiting(&hub, id));

    // Nor a copy of the bot.
    f.script
        .calls("lead", vec![("subagent", json!({"task": "work"}))]);
    f.script.calls("lead", vec![ask_user(series())]);
    f.script.text("lead", "nothing");
    f.script.text("lead", "done");
    let events = turn(&hub, id, &mut window, "use a copy").await;
    let copies: Vec<Request> = f
        .script
        .requests("lead")
        .into_iter()
        .filter(|r| r.system.contains("You are a subagent"))
        .collect();
    assert!(!copies.is_empty());
    for request in &copies {
        assert!(!tools_of(request).contains(&"ask_user"));
    }
    assert!(!events.iter().any(|e| matches!(e, Event::Questions { .. })));
    assert!(!awaiting(&hub, id));
}

#[tokio::test(start_paused = true)]
async fn a_second_call_in_the_turn_is_refused_whatever_came_first() {
    let Setup {
        f,
        hub,
        id,
        mut window,
    } = setup("ask-once");
    // Two series in one message: the first stands, the second is refused.
    f.script
        .calls("lead", vec![ask_user(series()), ask_user(series())]);
    let events = turn(&hub, id, &mut window, "ask twice").await;
    let r = results(&events);
    assert_eq!(r.len(), 2, "{r:?}");
    assert_eq!(r[0], (SHOWN.to_owned(), false));
    assert!(r[1].1 && r[1].0.contains("already called"), "{r:?}");
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, Event::Questions { .. }))
            .count(),
        1
    );
    assert_eq!(f.script.requests("lead").len(), 1, "the turn ended there");

    // A plan after the questions, and the questions after a plan: refused.
    let plan = ("present_plan", json!({"title": "t", "plan": "p"}));
    hub.set_plan(id, true).unwrap();
    f.script
        .calls("lead", vec![ask_user(series()), plan.clone()]);
    let events = turn(&hub, id, &mut window, "go").await;
    let r = results(&events);
    assert_eq!(r[0], (SHOWN.to_owned(), false));
    assert!(r[1].1 && r[1].0.contains("already called"), "{r:?}");
    assert!(
        hub.conversation(id).unwrap().plan_state.is_none(),
        "no plan was saved"
    );

    f.script.calls("lead", vec![plan, ask_user(series())]);
    let events = turn(&hub, id, &mut window, "again").await;
    let r = results(&events);
    assert!(!r[0].1, "{r:?}");
    assert!(r[1].1 && r[1].0.contains("already called"), "{r:?}");
    assert!(!events.iter().any(|e| matches!(e, Event::Questions { .. })));
}

#[tokio::test(start_paused = true)]
async fn a_malformed_call_is_refused_to_the_model_with_the_reason() {
    let Setup {
        f,
        hub,
        id,
        mut window,
    } = setup("ask-refused");
    let bad = json!({"questions": [{"title": "t", "kind": "single",
        "options": [{"label": "A"}, {"label": "a"}]}]});
    f.script.calls("lead", vec![ask_user(bad)]);
    f.script.text("lead", "sorry, let me retry");
    let events = turn(&hub, id, &mut window, "ask").await;
    let r = results(&events);
    assert_eq!(r.len(), 1);
    assert!(
        r[0].1 && r[0].0.contains("question 1") && r[0].0.contains("used twice"),
        "{r:?}"
    );
    // Nothing shown, and the turn went on.
    assert!(!events.iter().any(|e| matches!(e, Event::Questions { .. })));
    assert_eq!(f.script.requests("lead").len(), 2);
    assert!(!awaiting(&hub, id), "a refused call is not a series");
}

#[tokio::test(start_paused = true)]
async fn the_human_answers_and_the_model_reads_text() {
    let Setup {
        f,
        hub,
        id,
        mut window,
    } = setup("ask-answer");
    f.script.calls("lead", vec![ask_user(series())]);
    let events = turn(&hub, id, &mut window, "export").await;
    let call = call_id(&events);

    // Refused: unknown series, and replies that do not fit.
    let e = hub
        .answer_questions(id, "nope".into(), replies(), None)
        .await
        .unwrap_err()
        .to_string();
    assert!(e.contains("do not exist"), "{e}");
    let too_few = replies()[..2].to_vec();
    let e = hub
        .answer_questions(id, call.clone(), too_few, None)
        .await
        .unwrap_err()
        .to_string();
    assert!(e.contains("2 replies for 3"), "{e}");
    let mut bad = replies();
    bad[0] = Rep::Choices {
        selected: vec!["XML".into()],
        other: None,
    };
    let e = hub
        .answer_questions(id, call.clone(), bad, None)
        .await
        .unwrap_err()
        .to_string();
    assert!(e.contains("question 1") && e.contains("XML"), "{e}");
    assert!(awaiting(&hub, id), "a refusal changes nothing");
    assert_eq!(f.script.requests("lead").len(), 1);

    // Accepted: a message of the human, a turn.
    let gate = Arc::new(Semaphore::new(0));
    f.script
        .on("lead", Gate::Held(gate.clone()), Reply::Text("CSV it is"));
    hub.answer_questions(id, call.clone(), replies(), None)
        .await
        .unwrap();
    // A turn is running: a second answer (double click, other device) is refused.
    let e = hub
        .answer_questions(id, call.clone(), replies(), None)
        .await
        .unwrap_err()
        .to_string();
    assert!(e.contains("turn is running"), "{e}");
    // The database still says "waiting" until the end of the turn: not the list.
    assert!(!awaiting(&hub, id), "answered, the turn is running");
    gate.add_permits(1);
    let events = over(&mut window).await;
    assert!(!awaiting(&hub, id), "answered, the turn is over");
    // The other windows are told what the human said.
    let said = events.iter().find_map(|e| match e {
        Event::UserMessage {
            text,
            call_id,
            replies: r,
            ..
        } => {
            // The windows draw the replies, not the text.
            assert_eq!(call_id.as_deref(), Some(call.as_str()));
            assert_eq!(*r, replies());
            Some(text.clone())
        }
        _ => None,
    });
    let text = "Answers to your questions:\n\n1. Which format?\nCSV\n\n\
                2. Which columns?\na, other: z\n\n3. Overwrite?\n(skipped)";
    assert_eq!(said.as_deref(), Some(text));

    // The model read it as the next message, in words.
    let seen: Request = f.script.requests("lead").pop().unwrap();
    let last = seen.messages.last().unwrap();
    assert_eq!(last.role, Role::User);
    assert!(
        matches!(&last.content[..],
            [ContentPart::Replies { call_id, text: t, .. }] if *call_id == call && t == text),
        "{:?}",
        last.content
    );

    // Answered: no longer waiting, and not answerable twice.
    assert!(!awaiting(&hub, id));
    let h = history(&hub, id);
    assert_eq!(
        questions::find(&h, &call).unwrap().standing,
        Standing::Answered
    );
    let e = hub
        .answer_questions(id, call.clone(), replies(), None)
        .await
        .unwrap_err()
        .to_string();
    assert!(e.contains("already answered"), "{e}");
}

#[tokio::test(start_paused = true)]
async fn a_normal_message_leaves_the_series_without_an_answer() {
    let Setup {
        f,
        hub,
        id,
        mut window,
    } = setup("ask-instead");
    f.script.calls("lead", vec![ask_user(series())]);
    let events = turn(&hub, id, &mut window, "export").await;
    let call = call_id(&events);
    assert!(awaiting(&hub, id));

    f.script.text("lead", "fine, JSON then");
    turn(&hub, id, &mut window, "just use JSON").await;
    assert!(!awaiting(&hub, id));
    let h = history(&hub, id);
    assert_eq!(
        questions::find(&h, &call).unwrap().standing,
        Standing::Unanswered
    );
    let e = hub
        .answer_questions(id, call, replies(), None)
        .await
        .unwrap_err()
        .to_string();
    assert!(e.contains("no longer waiting"), "{e}");
    // The new messages did not make a new series.
    assert!(questions::pending(&h).is_none());
}

#[tokio::test(start_paused = true)]
async fn the_state_survives_an_export_and_an_import() {
    let Setup {
        f,
        hub,
        id,
        mut window,
    } = setup("ask-dump");
    f.script.calls("lead", vec![ask_user(series())]);
    let events = turn(&hub, id, &mut window, "export").await;
    let call = call_id(&events);

    let restore = |name: &str| {
        // Through JSON, as an export file is.
        let text = serde_json::to_string(&f.store.dump().unwrap()).unwrap();
        let dump = serde_json::from_str(&text).unwrap();
        let path =
            std::env::temp_dir().join(format!("veloce-ask-{name}-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let store = veloce_core::Store::open(&path).unwrap();
        store.restore(&dump).unwrap();
        store
    };
    // Pending.
    let restored = restore("pending");
    assert!(restored.conversation(id).unwrap().unwrap().awaiting_answer);

    // Answered: the replies are in the history, and still read as such.
    f.script.text("lead", "thanks");
    hub.answer_questions(id, call.clone(), replies(), None)
        .await
        .unwrap();
    over(&mut window).await;
    let restored = restore("answered");
    assert!(!restored.conversation(id).unwrap().unwrap().awaiting_answer);
    let (_, saved) = restored.load(&format!("chat#{id}")).unwrap();
    let saved: Vec<Message> = saved.into_iter().map(|(_, m)| m).collect();
    let series = questions::find(&saved, &call).unwrap();
    assert_eq!(series.standing, Standing::Answered);
    let kept = saved.iter().flat_map(|m| &m.content).find_map(|p| match p {
        ContentPart::Replies { replies: r, .. } => Some(r.clone()),
        _ => None,
    });
    assert_eq!(kept, Some(replies()));
}

#[tokio::test(start_paused = true)]
async fn the_activity_tells_when_questions_wait() {
    let Setup {
        f,
        hub,
        id,
        mut window,
    } = setup("ask-activity");
    let mut watch = hub.watch();
    let next = async |watch: &mut tokio::sync::broadcast::Receiver<veloce_proto::Activity>| {
        let a = tokio::time::timeout(Duration::from_secs(60), watch.recv())
            .await
            .expect("stuck")
            .unwrap();
        (a.state, a.awaiting_answer)
    };
    use veloce_proto::ConversationState::{Idle, Running};
    f.script.calls("lead", vec![ask_user(series())]);
    hub.send(id, "export".into(), None).await.unwrap();
    assert_eq!(next(&mut watch).await, (Running, false));
    over(&mut window).await;
    // True once the turn that asked is over, not before.
    assert_eq!(next(&mut watch).await, (Idle, true));
    assert!(hub.activity().iter().all(|a| a.awaiting_answer));

    // False as soon as a message leaves.
    f.script.text("lead", "ok");
    hub.send(id, "just JSON".into(), None).await.unwrap();
    assert_eq!(next(&mut watch).await, (Running, false));
    over(&mut window).await;
    assert_eq!(next(&mut watch).await, (Idle, false));
}

/// A message sent while the bot was still to ask: it is read by the next turn,
/// and nothing waits for the human any more.
#[tokio::test(start_paused = true)]
async fn a_message_sent_before_the_questions_leaves_nothing_waiting() {
    let Setup {
        f,
        hub,
        id,
        mut window,
    } = setup("ask-crossed");
    let held = Arc::new(Semaphore::new(0));
    let gate = Gate::Held(held.clone());
    f.script
        .on("lead", gate, Reply::Calls(vec![ask_user(series())]));
    f.script.text("lead", "as JSON then");
    hub.send(id, "export".into(), None).await.unwrap();
    tokio::time::sleep(Duration::from_secs(1)).await;
    hub.send(id, "in JSON".into(), None).await.unwrap();
    held.add_permits(1);
    over(&mut window).await;
    over(&mut window).await;
    assert_eq!(f.script.requests("lead").len(), 2);
    assert_eq!(questions::pending(&history(&hub, id)), None);
    assert!(!awaiting(&hub, id));
}
