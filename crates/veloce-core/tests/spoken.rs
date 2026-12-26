//! A message said out loud: the bot knows it, for that message only.

mod script;

use script::*;
use veloce_proto::{Command, ContentPart, Message};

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
    finish(&mut handle).await;
    send(&mut handle, message("and now?")).await;
    finish(&mut handle).await;
    let requests = f.script.requests("lead");
    assert_eq!(spoken(&requests[0].messages), [true]);
    assert_eq!(spoken(&requests[1].messages), [true, false]);
}
