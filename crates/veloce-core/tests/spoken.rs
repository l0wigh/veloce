//! A message said out loud: the bot knows it, for that message only.

mod script;

use script::*;
use veloce_proto::{Command, ContentPart, Event, Message};

fn spoken(messages: &[Message]) -> Vec<bool> {
    let users = messages
        .iter()
        .filter(|m| m.role == veloce_proto::Role::User);
    users
        .map(|m| m.content.contains(&ContentPart::Spoken))
        .collect()
}

#[tokio::test(start_paused = true)]
async fn a_spoken_message_asks_for_a_spoken_reply() {
    let f = fixture("spoken", "yolo");
    f.script.text("lead", "Oui.");
    f.script.text("lead", "Written.");
    let mut handle = f.session();
    let say = Command::Spoken {
        text: "Ça va ?".into(),
        reasoning: None,
        attachments: Vec::new(),
    };
    send(&mut handle, say).await;
    let events = finish(&mut handle).await;
    let heard = events.iter().find_map(|e| match e {
        Event::UserMessage { text, spoken, .. } => Some((text.clone(), *spoken)),
        _ => None,
    });
    // What the human reads does not hold the instruction.
    assert_eq!(heard, Some(("Ça va ?".to_owned(), true)));
    send(&mut handle, message("and now?")).await;
    let events = finish(&mut handle).await;
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Event::UserMessage { spoken: false, .. }))
    );
    let requests = f.script.requests("lead");
    assert_eq!(spoken(&requests[0].messages), [true]);
    assert_eq!(spoken(&requests[1].messages), [true, false]);
}
