//! A message whose turn failed before any answer is read by the next turn.

use super::*;

/// The texts of the human in the last request of a bot, oldest first.
fn read_by(f: &Fixture, bot: &str) -> Vec<String> {
    let last = f.script.requests(bot).pop().unwrap();
    last.messages
        .iter()
        .filter(|m| m.role == Role::User)
        .flat_map(|m| m.content.first())
        .filter_map(|p| match p {
            ContentPart::Text { text } | ContentPart::Replies { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

async fn say(s: &mut Setup, text: &str) {
    s.hub.send(s.id, text.into(), None).await.unwrap();
    one_turn(&mut s.window).await;
}

#[tokio::test(start_paused = true)]
async fn the_next_turn_of_a_goal_reads_it() {
    let mut s = setup("kept-goal");
    s.f.script.on("lead", Gate::Open, Reply::Fail);
    s.f.script.calls("lead", vec![done("finished")]);
    start(&s.hub, s.id, "Export the notes").await;
    until_phase(&mut s.window, GoalPhase::Reported).await;
    assert_eq!(read_by(&s.f, "lead"), ["Export the notes"]);
    let kept = history(&s.hub, s.id);
    assert_eq!(kept[0].plain_text(), "Export the notes", "{kept:?}");
    assert_eq!(nudges(&kept).len(), 1);
}

#[tokio::test(start_paused = true)]
async fn without_a_goal_the_next_message_comes_with_it() {
    let mut s = setup("kept-chat");
    s.f.script.on("lead", Gate::Open, Reply::Fail);
    s.f.script.on("lead", Gate::Open, Reply::Limit);
    say(&mut s, "one").await;
    say(&mut s, "two").await;
    say(&mut s, "three").await;
    assert_eq!(read_by(&s.f, "lead"), ["one", "two", "three"]);
    // Kept once answered, and said once.
    say(&mut s, "four").await;
    assert_eq!(read_by(&s.f, "lead"), ["one", "two", "three", "four"]);
}

#[tokio::test(start_paused = true)]
async fn sent_again_it_is_said_once() {
    let mut s = setup("kept-again");
    s.f.script.on("lead", Gate::Open, Reply::Fail);
    say(&mut s, "one").await;
    say(&mut s, "one").await;
    assert_eq!(read_by(&s.f, "lead"), ["one"]);
}

/// Kept, it would make every turn fail.
#[tokio::test(start_paused = true)]
async fn one_the_provider_refuses_is_not_kept() {
    let mut s = setup("kept-refused");
    s.f.script.on("lead", Gate::Open, Reply::Refused);
    say(&mut s, "bad").await;
    say(&mut s, "good").await;
    assert_eq!(read_by(&s.f, "lead"), ["good"]);
}

#[tokio::test(start_paused = true)]
async fn a_stop_leaves_its_message_and_not_the_ones_before() {
    let mut s = setup("kept-stop");
    s.f.script.on("lead", Gate::Open, Reply::Fail);
    let held = Arc::new(Semaphore::new(0));
    s.f.script
        .on("lead", Gate::Held(held), Reply::Text("never"));
    say(&mut s, "one").await;
    s.hub.send(s.id, "two".into(), None).await.unwrap();
    while s.f.script.requests("lead").len() < 2 {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    s.hub.cancel(s.id).await.unwrap();
    one_turn(&mut s.window).await;
    say(&mut s, "three").await;
    assert_eq!(read_by(&s.f, "lead"), ["one", "three"]);
}

/// The usual way out of a used up quota.
#[tokio::test(start_paused = true)]
async fn another_model_reads_it() {
    let s = setup("kept-model");
    let mut f = s.f;
    f.team.tasks = Some(Arc::new(TaskStore::open(f.store.clone()).unwrap()));
    drop((s.hub, s.window));
    let hub = Hub::new(f.team.clone());
    let id = hub.create("lead", f.folder.to_str()).unwrap().id;
    let mut window = hub.open(id).unwrap();
    f.script.on("lead", Gate::Open, Reply::Limit);
    hub.send(id, "one".into(), None).await.unwrap();
    one_turn(&mut window).await;
    hub.set_model(id, Some(("s", "other"))).await.unwrap();
    let mut window = hub.open(id).unwrap();
    hub.send(id, "two".into(), None).await.unwrap();
    one_turn(&mut window).await;
    assert_eq!(read_by(&f, "other"), ["one", "two"]);
}
