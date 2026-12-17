//! What the hub says is worth telling someone who is away.

mod script;

use std::sync::Arc;
use std::time::Duration;

use script::*;
use tokio::sync::{Semaphore, broadcast};
use veloce_core::hub::{Hub, Notable, Notice};

/// Every notice until nothing more can happen.
async fn told(notices: &mut broadcast::Receiver<Notice>) -> Vec<(String, Notable)> {
    tokio::time::sleep(Duration::from_secs(1)).await;
    let told = std::iter::from_fn(|| notices.try_recv().ok());
    told.map(|n| (n.bot, n.what)).collect()
}

fn of_lead(what: Notable) -> (String, Notable) {
    ("lead".to_owned(), what)
}

#[tokio::test(start_paused = true)]
async fn one_notice_per_turn_none_for_the_consulted_nor_for_a_stopped_one() {
    let f = fixture("notices", "yolo");
    let hub = Hub::new(f.team.clone());
    let id = hub.create("lead", None).unwrap().id;
    let mut notices = hub.notices();
    let send = async |text: &str| hub.send(id, text.into(), None).await.unwrap();

    f.script
        .calls("lead", vec![ask("x", "why"), ask("y", "how")]);
    send("go").await;
    assert_eq!(told(&mut notices).await, [of_lead(Notable::Finished)]);

    f.script.on("lead", Gate::Open, Reply::Fail);
    send("again").await;
    assert_eq!(told(&mut notices).await, [of_lead(Notable::Failed)]);

    let gate = Arc::new(Semaphore::new(0));
    f.script.on("lead", Gate::Held(gate), Reply::Text("never"));
    send("wait").await;
    assert_eq!(told(&mut notices).await, []);
    hub.cancel(id).await.unwrap();
    assert_eq!(told(&mut notices).await, []);
}

#[tokio::test(start_paused = true)]
async fn a_permission_is_told_even_when_a_consulted_bot_asks_it() {
    let f = fixture("notices-ask", "strict");
    let hub = Hub::new(f.team.clone());
    let id = hub.create("lead", None).unwrap().id;
    let mut notices = hub.notices();
    f.script.calls("lead", vec![ask("x", "do it")]);
    f.script.calls("x", vec![write("a.txt", "a")]);
    hub.send(id, "go".into(), None).await.unwrap();
    assert_eq!(told(&mut notices).await, [of_lead(Notable::Permission)]);
}
