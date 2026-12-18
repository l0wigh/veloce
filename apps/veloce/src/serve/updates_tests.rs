//! The states of an update, with a system that only counts. The clock is
//! paused: a sleep only ends once nothing else can happen.

use std::sync::atomic::{AtomicUsize, Ordering};

use futures::{StreamExt, stream};
use tokio::sync::Semaphore;
use veloce_core::Team;
use veloce_providers::{Chunk, ChunkStream, Provider, Request};

use super::*;

struct Fake {
    offered: Mutex<Option<&'static str>>,
    how: UpdateHow,
    /// Holds the downloads back.
    download: Semaphore,
    refuse_launch: bool,
    launches: AtomicUsize,
    restores: AtomicUsize,
    report: Mutex<Option<Failure>>,
    /// Calls of `check`.
    checks: AtomicUsize,
    /// `check` fails.
    offline: std::sync::atomic::AtomicBool,
}

impl Default for Fake {
    fn default() -> Self {
        Self {
            offered: Mutex::new(Some("9.0.0")),
            how: UpdateHow::Service,
            download: Semaphore::new(100),
            refuse_launch: false,
            launches: AtomicUsize::new(0),
            restores: AtomicUsize::new(0),
            report: Mutex::default(),
            checks: AtomicUsize::new(0),
            offline: Default::default(),
        }
    }
}

impl System for Fake {
    fn check(&self) -> BoxFuture<'_, Result<Option<String>>> {
        self.checks.fetch_add(1, Ordering::SeqCst);
        let offered = self.offered.lock().unwrap().map(str::to_owned);
        let offline = self.offline.load(Ordering::SeqCst);
        Box::pin(async move {
            anyhow::ensure!(!offline, "no network");
            Ok(offered)
        })
    }

    fn download(&self) -> BoxFuture<'_, Result<Option<Release>>> {
        let offered = *self.offered.lock().unwrap();
        Box::pin(async move {
            self.download.acquire().await.unwrap().forget();
            Ok(offered.map(|version| Release {
                version: version.into(),
                binary: Vec::new(),
            }))
        })
    }

    fn how(&self) -> UpdateHow {
        self.how
    }

    fn launch(&self, _: &Release) -> Result<()> {
        self.launches.fetch_add(1, Ordering::SeqCst);
        anyhow::ensure!(!self.refuse_launch, "no systemd-run");
        Ok(())
    }

    fn report(&self) -> Option<Failure> {
        self.report.lock().unwrap().take()
    }

    fn restore(&self) -> Result<()> {
        self.restores.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

/// Answers once the test says so.
struct Held(Arc<Semaphore>);

impl Provider for Held {
    fn stream(&self, _: Request) -> ChunkStream {
        let held = self.0.clone();
        let reply = async move {
            held.acquire().await.unwrap().forget();
            stream::iter([
                Ok(Chunk::Text("done".into())),
                Ok(Chunk::Done {
                    usage: Default::default(),
                    stop_reason: None,
                }),
            ])
        };
        Box::pin(stream::once(reply).flatten())
    }
}

struct Setup {
    hub: Arc<Hub>,
    updates: Arc<Updates>,
    fake: Arc<Fake>,
    notices: broadcast::Receiver<Notice>,
    /// Lets one reply of the bot through.
    reply: Arc<Semaphore>,
    conversation: i64,
}

impl Setup {
    /// A version already found.
    async fn new(test: &str, fake: Fake) -> Self {
        let home =
            std::env::temp_dir().join(format!("veloce-updates-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join("bots")).unwrap();
        std::fs::write(home.join("config.toml"), "[providers.s]\nkind = \"mock\"\n").unwrap();
        std::fs::write(
            home.join("bots/a.toml"),
            "name='a'\nprovider='s'\nmodel='m'\n",
        )
        .unwrap();
        let cache = home.join("cache");
        let mut team = Team::new(home, None, None);
        team.attachments = veloce_core::Attachments::new(cache);
        let reply = Arc::new(Semaphore::new(0));
        let held = reply.clone();
        team.providers = Arc::new(move |_, _| Ok(Arc::new(Held(held.clone()))));
        team.open_store().unwrap();
        let hub = Arc::new(Hub::new(team));
        let conversation = hub.create("a", None).unwrap().id;
        let (sender, notices) = broadcast::channel(64);
        let fake = Arc::new(fake);
        let updates = Updates::new(Some(fake.clone()), sender);
        updates.check(false, Limit::None).await.unwrap();
        Self {
            hub,
            updates,
            fake,
            notices,
            reply,
            conversation,
        }
    }

    async fn work(&self) {
        self.hub
            .send(self.conversation, "go".into(), None)
            .await
            .unwrap();
        settle().await;
    }

    async fn install(&self, now: bool) -> (UpdateStatus, Vec<Activity>) {
        let done = self.updates.install(self.hub.clone(), now).await.unwrap();
        settle().await;
        done
    }

    fn state(&self) -> UpdatePhase {
        self.updates.status().state
    }

    fn launches(&self) -> usize {
        self.fake.launches.load(Ordering::SeqCst)
    }

    fn told(&mut self) -> Vec<UpdatePhase> {
        std::iter::from_fn(|| self.notices.try_recv().ok())
            .map(|n| match n {
                Notice::Update(status) => status.state,
                other => panic!("{other:?}"),
            })
            .collect()
    }

    /// Whether a message is taken, which it is not while being replaced.
    async fn takes_messages(&self) -> bool {
        let sent = self.hub.send(self.conversation, "hi".into(), None).await;
        sent.is_ok()
    }
}

/// Also lets the blocking tasks end.
async fn settle() {
    tokio::time::sleep(Duration::from_millis(100)).await;
}

#[tokio::test(start_paused = true)]
async fn at_rest_it_installs_once_and_refuses_turns_until_the_restart() {
    let mut s = Setup::new("now", Fake::default()).await;
    assert_eq!(s.told(), [UpdatePhase::Available]);
    let (_, busy) = s.install(true).await;
    assert!(busy.is_empty());
    assert_eq!(s.state(), UpdatePhase::Restarting);
    assert_eq!(s.told(), [UpdatePhase::Installing, UpdatePhase::Restarting]);
    // A second click, from here or another window.
    s.install(true).await;
    s.install(false).await;
    assert_eq!(s.updates.cancel().state, UpdatePhase::Restarting);
    assert_eq!(s.launches(), 1);
    assert!(!s.takes_messages().await);
}

#[tokio::test(start_paused = true)]
async fn now_is_refused_while_a_bot_works() {
    let s = Setup::new("refused", Fake::default()).await;
    s.work().await;
    let (status, busy) = s.install(true).await;
    assert_eq!(status.state, UpdatePhase::Available);
    assert_eq!(busy.len(), 1);
    assert_eq!(busy[0].conversation, s.conversation);
    assert_eq!(s.launches(), 0);
    assert!(s.takes_messages().await);
}

#[tokio::test(start_paused = true)]
async fn waiting_installs_when_the_last_turn_ends() {
    let s = Setup::new("wait", Fake::default()).await;
    s.work().await;
    s.install(false).await;
    // A message sent meanwhile is still taken, and waited for.
    assert!(s.takes_messages().await);
    settle().await;
    assert_eq!((s.state(), s.launches()), (UpdatePhase::Waiting, 0));
    s.reply.add_permits(1);
    settle().await;
    assert_eq!((s.state(), s.launches()), (UpdatePhase::Waiting, 0));
    s.reply.add_permits(1);
    settle().await;
    assert_eq!((s.state(), s.launches()), (UpdatePhase::Restarting, 1));
}

#[tokio::test(start_paused = true)]
async fn a_cancelled_wait_installs_nothing() {
    let s = Setup::new("cancel", Fake::default()).await;
    s.work().await;
    s.install(false).await;
    assert_eq!(s.updates.cancel().state, UpdatePhase::Available);
    s.reply.add_permits(1);
    settle().await;
    assert_eq!((s.state(), s.launches()), (UpdatePhase::Available, 0));
    assert!(s.takes_messages().await);
}

#[tokio::test(start_paused = true)]
async fn a_download_is_cancelled_too_and_a_bot_started_during_one_is_waited_for() {
    let fake = Fake {
        download: Semaphore::new(0),
        ..Fake::default()
    };
    let s = Setup::new("download", fake).await;
    s.install(false).await;
    s.updates.cancel();
    s.fake.download.add_permits(1);
    settle().await;
    assert_eq!((s.state(), s.launches()), (UpdatePhase::Available, 0));
    // The cancelled download has not taken the permit.
    s.fake.download.acquire().await.unwrap().forget();

    s.install(true).await;
    assert_eq!(s.state(), UpdatePhase::Installing);
    s.work().await;
    s.fake.download.add_permits(1);
    settle().await;
    assert_eq!((s.state(), s.launches()), (UpdatePhase::Waiting, 0));
}

#[tokio::test(start_paused = true)]
async fn a_helper_that_cannot_start_opens_the_door_again() {
    let fake = Fake {
        refuse_launch: true,
        ..Fake::default()
    };
    let s = Setup::new("no-helper", fake).await;
    s.install(true).await;
    let status = s.updates.status();
    assert_eq!(status.state, UpdatePhase::Failed);
    assert!(status.error.unwrap().contains("no systemd-run"));
    assert!(s.takes_messages().await);
}

#[tokio::test(start_paused = true)]
async fn a_report_or_a_long_silence_ends_the_wait_for_the_restart() {
    let s = Setup::new("report", Fake::default()).await;
    s.install(true).await;
    *s.fake.report.lock().unwrap() = Some(Failure {
        version: "9.0.0".into(),
        error: "did not start".into(),
    });
    tokio::time::sleep(Duration::from_secs(2)).await;
    let status = s.updates.status();
    assert_eq!(status.error.as_deref(), Some("did not start"));
    assert_eq!(s.fake.restores.load(Ordering::SeqCst), 0);

    // Retried: this time, nothing ever comes.
    s.install(true).await;
    tokio::time::sleep(Duration::from_secs(GIVE_UP - 10)).await;
    assert_eq!(s.state(), UpdatePhase::Restarting);
    assert!(!s.takes_messages().await);
    tokio::time::sleep(Duration::from_secs(20)).await;
    assert_eq!(s.state(), UpdatePhase::Failed);
    assert_eq!(s.fake.restores.load(Ordering::SeqCst), 1);
    assert!(s.takes_messages().await);
}

#[tokio::test(start_paused = true)]
async fn a_server_that_is_not_the_service_installs_nothing() {
    let fake = Fake {
        how: UpdateHow::Manual,
        ..Fake::default()
    };
    let s = Setup::new("manual", fake).await;
    assert_eq!(s.updates.status().how, UpdateHow::Manual);
    for now in [true, false] {
        assert!(s.updates.install(s.hub.clone(), now).await.is_err());
    }
    assert_eq!((s.state(), s.launches()), (UpdatePhase::Available, 0));
}

#[tokio::test(start_paused = true)]
async fn a_reported_failure_stays_until_someone_checks() {
    let fake = Fake::default();
    *fake.report.lock().unwrap() = Some(Failure {
        version: "9.0.0".into(),
        error: "rolled back".into(),
    });
    let (sender, _notices) = broadcast::channel(8);
    let fake = Arc::new(fake);
    let updates = Updates::new(Some(fake.clone()), sender);
    updates.start();
    assert_eq!(updates.status().state, UpdatePhase::Failed);
    updates.check(false, Limit::None).await.unwrap();
    assert_eq!(updates.status().error.as_deref(), Some("rolled back"));
    assert_eq!(
        updates.check(true, Limit::None).await.unwrap().state,
        UpdatePhase::Available
    );
    *fake.offered.lock().unwrap() = None;
    assert_eq!(
        updates.check(false, Limit::None).await.unwrap().state,
        UpdatePhase::Idle
    );
}

fn counted() -> (Arc<Fake>, Arc<Updates>) {
    let (sender, _notices) = broadcast::channel(8);
    let fake = Arc::new(Fake::default());
    (fake.clone(), Updates::new(Some(fake), sender))
}

fn checks(fake: &Fake) -> usize {
    fake.checks.load(Ordering::SeqCst)
}

#[tokio::test(start_paused = true)]
async fn quiet_checks_ask_the_source_once_in_ten_minutes() {
    let (fake, updates) = counted();
    updates.check(false, Limit::Soon).await.unwrap();
    tokio::time::advance(Duration::from_secs(60)).await;
    let status = updates.check(false, Limit::Soon).await.unwrap();
    assert_eq!((checks(&fake), status.state), (1, UpdatePhase::Available));
    tokio::time::advance(CHECK_AT_MOST).await;
    updates.check(false, Limit::Soon).await.unwrap();
    assert_eq!(checks(&fake), 2);
}

#[tokio::test(start_paused = true)]
async fn a_check_asked_for_ignores_the_limit_and_counts_for_it() {
    let (fake, updates) = counted();
    updates.check(false, Limit::Soon).await.unwrap();
    updates.check(true, Limit::None).await.unwrap();
    updates.check(true, Limit::None).await.unwrap();
    assert_eq!(checks(&fake), 3);
    updates.check(false, Limit::Soon).await.unwrap();
    assert_eq!(checks(&fake), 3);
}

#[tokio::test(start_paused = true)]
async fn a_network_error_is_not_a_check() {
    let (fake, updates) = counted();
    fake.offline.store(true, Ordering::SeqCst);
    assert!(updates.check(false, Limit::Soon).await.is_err());
    fake.offline.store(false, Ordering::SeqCst);
    updates.check(false, Limit::Soon).await.unwrap();
    assert_eq!(checks(&fake), 2);
}

#[tokio::test(start_paused = true)]
async fn a_quiet_check_keeps_a_failure_and_a_loud_one_forgets_it() {
    let (fake, updates) = counted();
    *fake.report.lock().unwrap() = Some(Failure {
        version: "9.0.0".into(),
        error: "rolled back".into(),
    });
    updates.start();
    updates.check(false, Limit::Soon).await.unwrap();
    assert_eq!(updates.status().state, UpdatePhase::Failed);
    tokio::time::advance(CHECK_AT_MOST).await;
    updates.check(false, Limit::Soon).await.unwrap();
    assert_eq!(updates.status().error.as_deref(), Some("rolled back"));
    updates.check(true, Limit::None).await.unwrap();
    assert_eq!(updates.status().state, UpdatePhase::Available);
}

#[tokio::test(start_paused = true)]
async fn the_background_loop_looks_again_every_hour_even_after_a_quiet_check() {
    let (fake, updates) = counted();
    updates.start();
    tokio::time::sleep(FIRST_CHECK + Duration::from_secs(1)).await;
    assert_eq!(checks(&fake), 1);
    // A window opening just before the hourly look must not make it skip.
    tokio::time::sleep(CHECK_EVERY - Duration::from_secs(60)).await;
    updates.check(false, Limit::Soon).await.unwrap();
    assert_eq!(checks(&fake), 2);
    tokio::time::sleep(Duration::from_secs(120)).await;
    assert_eq!(checks(&fake), 3);
    tokio::time::sleep(CHECK_EVERY).await;
    assert_eq!(checks(&fake), 4);
}
