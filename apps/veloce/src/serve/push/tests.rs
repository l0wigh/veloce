use aws_lc_rs::agreement;
use futures::future::{BoxFuture, FutureExt};

use super::*;
use veloce_proto::GoalReason;

/// Keeps what would have left; nothing does.
#[derive(Default)]
struct Fake {
    sent: Mutex<Vec<send::Push>>,
    status: Mutex<u16>,
}

impl Transport for Fake {
    fn post(&self, push: send::Push) -> BoxFuture<'static, Option<u16>> {
        lock(&self.sent).push(push);
        let status = *lock(&self.status);
        async move { Some(status) }.boxed()
    }
}

struct Setup {
    push: Arc<Push>,
    fake: Arc<Fake>,
    store: Arc<Store>,
    notices: broadcast::Sender<Notice>,
    dir: PathBuf,
}

fn setup(test: &str) -> Setup {
    let dir = std::env::temp_dir().join(format!("veloce-push-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut team = veloce_core::team::Team::new(dir.clone(), None, None);
    team.open_store().unwrap();
    let store = team.store().unwrap().clone();
    let fake = Arc::new(Fake::default());
    *lock(&fake.status) = 201;
    let notices = broadcast::channel(16).0;
    let push = Push::new(
        dir.clone(),
        Some(store.clone()),
        Some("https://v.example.org".into()),
        notices.clone(),
        fake.clone(),
    );
    Setup {
        push,
        fake,
        store,
        notices,
        dir,
    }
}

fn pair(store: &Store) -> i64 {
    let new = store.create_pairing(Duration::from_secs(60)).unwrap();
    store.redeem_pairing(&new.secret, "phone").unwrap().1.id
}

fn params(endpoint: &str) -> Value {
    let key = agreement::PrivateKey::generate(&agreement::ECDH_P256).unwrap();
    json!({
        "endpoint": endpoint,
        "p256dh": webpush::encode(key.compute_public_key().unwrap().as_ref()),
        "auth": webpush::encode(&[7; 16]),
        "lang": "fr",
    })
}

fn subscribe(setup: &Setup, device: i64, endpoint: &str) {
    let value = params(endpoint);
    setup.push.subscribe(Some(device), &Params(&value)).unwrap();
}

fn event(what: Notable) -> Happened {
    Happened {
        conversation: 4,
        bot: "coder".into(),
        what,
    }
}

fn count(setup: &Setup) -> usize {
    setup
        .push
        .load()
        .unwrap()
        .map_or(0, |s| s.subscriptions.len())
}

const A: &str = "https://push.example.org/a";
const B: &str = "https://push.example.org/b";

#[tokio::test(start_paused = true)]
async fn sends_each_event_once_per_device_unless_a_window_answers() {
    let setup = setup("events");
    // Nobody subscribed: nothing is made.
    setup.push.tell(event(Notable::Finished)).await;
    assert!(!setup.dir.join(FILE).exists());
    subscribe(&setup, pair(&setup.store), A);

    for what in [Notable::Permission, Notable::Finished, Notable::Failed] {
        setup.push.tell(event(what)).await;
    }
    let sent = std::mem::take(&mut *lock(&setup.fake.sent));
    assert_eq!(sent.len(), 3);
    let header = |i: usize, name| {
        let found = sent[i].headers.iter().find(|h| h.0 == name);
        found.unwrap().1.clone()
    };
    assert_eq!(header(0, "urgency"), "high");
    assert_eq!(header(0, "ttl"), "600");
    assert_eq!(header(1, "topic"), "conversation-4");
    // Android holds back what is not urgent while the phone sleeps; what waits
    // for the human keeps a day to reach a phone that is off.
    for i in [1, 2] {
        assert_eq!(header(i, "urgency"), "high");
        assert_eq!(header(i, "ttl"), "86400");
    }
    assert_eq!(text("fr", Notable::Finished), "Le tour est terminé");
    assert_eq!(text("de", Notable::Failed), "The turn failed");
    // A plan to review and a report to close are told on their own.
    assert_eq!(text("fr", Notable::PlanReady), "Plan prêt à relire");
    assert_eq!(text("fr", Notable::ReportReady), "Bilan du plan prêt");
    assert_eq!(text("en", Notable::PlanReady), "Plan ready for review");
    // Questions for the human replace the notice of the end of the turn.
    assert_eq!(text("fr", Notable::Questions), "Te pose une question");
    assert_eq!(text("en", Notable::Questions), "Asks you a question");
    // A goal: told once, when it ends, with the reason.
    assert_eq!(
        text("fr", Notable::GoalStopped(GoalReason::Cap)),
        "Objectif arrêté : plafond de dépense atteint"
    );
    assert_eq!(
        text("en", Notable::GoalStopped(GoalReason::NoProgress)),
        "Goal stopped: no progress"
    );
    assert_eq!(
        text("fr", Notable::GoalReported),
        "Objectif atteint : confirme la fin"
    );
    assert_eq!(
        text("en", Notable::GoalPaused(GoalReason::Subscription)),
        "Goal paused: subscription limit"
    );
    assert_eq!(
        text("fr", Notable::GoalPaused(GoalReason::Waiting)),
        "Objectif en pause : le bot t'attend"
    );

    // A window that says it shows the conversation: silence.
    let mut asked = setup.notices.subscribe();
    let push = setup.push.clone();
    let window = tokio::spawn(async move {
        match asked.recv().await.unwrap() {
            Notice::Presence { conversation, ask } => {
                assert_eq!(conversation, 4);
                push.seen(ask);
            }
            other => panic!("{other:?}"),
        }
    });
    setup.push.tell(event(Notable::Finished)).await;
    window.await.unwrap();
    assert!(lock(&setup.fake.sent).is_empty());

    // One that is connected but says nothing does not count.
    let _silent = setup.notices.subscribe();
    setup.push.tell(event(Notable::Finished)).await;
    assert_eq!(lock(&setup.fake.sent).len(), 1);
}

#[tokio::test]
async fn an_expired_subscription_is_removed() {
    let setup = setup("expired");
    subscribe(&setup, pair(&setup.store), A);
    for (status, left) in [(500, 1), (410, 0)] {
        *lock(&setup.fake.status) = status;
        setup.push.tell(event(Notable::Finished)).await;
        assert_eq!(count(&setup), left, "{status}");
    }
    subscribe(&setup, pair(&setup.store), B);
    *lock(&setup.fake.status) = 404;
    setup.push.tell(event(Notable::Finished)).await;
    assert_eq!(count(&setup), 0);
}

#[tokio::test]
async fn a_revoked_device_gets_nothing_and_loses_its_subscription() {
    let setup = setup("revoked");
    let (first, second) = (pair(&setup.store), pair(&setup.store));
    subscribe(&setup, first, A);
    subscribe(&setup, second, B);
    // By another process: the server was told nothing.
    setup.store.revoke_device(first).unwrap();
    setup.push.tell(event(Notable::Finished)).await;
    let sent = std::mem::take(&mut *lock(&setup.fake.sent));
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].endpoint, B);
    assert_eq!(count(&setup), 1);
    setup.push.forget(second);
    assert_eq!(count(&setup), 0);
}

#[tokio::test]
async fn a_device_sees_only_its_own_subscription() {
    let setup = setup("own");
    let (first, second) = (pair(&setup.store), pair(&setup.store));
    subscribe(&setup, first, A);
    let status = |device, endpoint| setup.push.status(device, Some(endpoint), "en").unwrap();
    assert_eq!(status(Some(first), A)["subscribed"], true);
    assert_eq!(status(Some(second), A)["subscribed"], false);
    // The token, without a paired device, gets nothing.
    assert_eq!(status(None, A)["available"], false);
    assert_eq!(status(None, A)["key"], Value::Null);
    let value = params(B);
    assert!(setup.push.subscribe(None, &Params(&value)).is_err());
    let answer = status(Some(first), A).to_string();
    let saved = setup.push.load().unwrap().unwrap();
    assert!(!answer.contains(&saved.key) && !answer.contains(A));
    for bad in ["http://push.example.org/a", "https://192.168.0.1/a"] {
        let value = params(bad);
        let error = setup.push.subscribe(Some(first), &Params(&value));
        assert!(!error.unwrap_err().to_string().contains(bad), "{bad}");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(setup.dir.join(FILE)).unwrap();
        assert_eq!(mode.permissions().mode() & 0o777, 0o600);
    }
    std::fs::write(setup.dir.join(FILE), r#"{"key":"SECRET"}"#).unwrap();
    let error = setup.push.load().err().unwrap().to_string();
    assert!(!error.contains("SECRET"), "{error}");
}
