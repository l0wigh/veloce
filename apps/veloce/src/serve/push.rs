//! Notifications: the subscriptions of the paired devices, `push.*`, and what
//! is sent when a permission is asked or a turn ends.

mod send;
#[cfg(test)]
mod tests;
mod webpush;

use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::{Notify, Semaphore, broadcast};
use veloce_core::hub::{Notable, Notice as Happened};
use veloce_memory::Store;
use veloce_proto::GoalReason;

use super::Notice;
use super::rpc::{Client, Outcome, Params, reply, unknown};
pub use send::{Internet, Transport};

/// In the global folder, which no file tool may touch. Holds the private key
/// and the addresses: never exported, logged or sent to an interface.
const FILE: &str = "push.json";
/// How long a window has to say it shows the conversation.
const LOOK: Duration = Duration::from_secs(2);
/// Notifications being sent at once; the next ones wait in the hub's queue.
const AT_ONCE: usize = 8;

/// Implemented methods of this module, announced by `server.hello`.
pub const METHODS: &[&str] = &[
    "push.status",
    "push.subscribe",
    "push.unsubscribe",
    "push.seen",
];

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    /// PKCS#8 of the VAPID key pair, base64url.
    key: String,
    subscriptions: Vec<Subscription>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Subscription {
    device: i64,
    /// With `device`, tells it from a later one that got the same number.
    created: i64,
    endpoint: String,
    p256dh: String,
    auth: String,
    lang: String,
}

pub struct Push {
    global: PathBuf,
    store: Option<Arc<Store>>,
    public_url: Option<String>,
    notices: broadcast::Sender<Notice>,
    transport: Arc<dyn Transport>,
    /// Held while the file is read then written.
    file: Mutex<()>,
    /// Questions to the windows that wait for an answer.
    asked: Mutex<HashMap<u64, Arc<Notify>>>,
    next: AtomicU64,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn text(lang: &str, what: Notable) -> String {
    let word = |key: &str| {
        veloce_i18n::embedded(lang)
            .remove(key)
            .or_else(|| veloce_i18n::embedded(veloce_i18n::DEFAULT_LANG).remove(key))
            .unwrap_or_default()
    };
    let because = |key: &str, reason: GoalReason| {
        let reason = serde_json::to_value(reason)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_default();
        word(key).replace("{reason}", &word(&format!("push.goal_reason_{reason}")))
    };
    let key = match what {
        Notable::Permission => "push.permission",
        Notable::Finished => "push.finished",
        Notable::Failed => "push.failed",
        Notable::PlanReady => "push.plan_ready",
        Notable::ReportReady => "push.report_ready",
        Notable::Questions => "push.questions",
        Notable::GoalReported => "push.goal_reported",
        Notable::GoalPaused(reason) => return because("push.goal_paused", reason),
        Notable::GoalStopped(reason) => return because("push.goal_stopped", reason),
    };
    word(key)
}

impl Push {
    pub fn new(
        global: PathBuf,
        store: Option<Arc<Store>>,
        public_url: Option<String>,
        notices: broadcast::Sender<Notice>,
        transport: Arc<dyn Transport>,
    ) -> Arc<Self> {
        Arc::new(Self {
            global,
            store,
            public_url,
            notices,
            transport,
            file: Mutex::default(),
            asked: Mutex::default(),
            next: AtomicU64::new(1),
        })
    }

    /// For the tests of the other modules: nothing to read, nobody to tell.
    #[cfg(test)]
    pub fn idle() -> Arc<Self> {
        let notices = broadcast::channel(1).0;
        let transport = Arc::new(Internet::new().expect("HTTP client"));
        Self::new(PathBuf::new(), None, None, notices, transport)
    }

    /// Sends what happens, in a task of its own: no turn ever waits for it.
    pub fn watch(self: Arc<Self>, mut happened: broadcast::Receiver<Happened>) {
        tokio::spawn(async move {
            let slots = Arc::new(Semaphore::new(AT_ONCE));
            loop {
                let event = match happened.recv().await {
                    Ok(event) => event,
                    // Too many at once: the oldest are dropped.
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => return,
                };
                let Ok(slot) = slots.clone().acquire_owned().await else {
                    return;
                };
                let push = self.clone();
                tokio::spawn(async move {
                    push.tell(event).await;
                    drop(slot);
                });
            }
        });
    }

    /// Without the file, nothing was ever set up.
    fn load(&self) -> Result<Option<Saved>> {
        let path = self.global.join(FILE);
        // The parser's error would quote the content.
        let unreadable = || anyhow!(veloce_i18n::t!("push.unreadable", path = path.display()));
        match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map(Some)
                .map_err(|_| unreadable()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(_) => Err(unreadable()),
        }
    }

    /// Replaces the file at once, readable by the user only from the start.
    fn save(&self, saved: &Saved) -> Result<()> {
        let path = self.global.join(FILE);
        let number = self.next.fetch_add(1, Ordering::Relaxed);
        let temporary = self
            .global
            .join(format!("{FILE}.{}-{number}", std::process::id()));
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let written = options.open(&temporary).and_then(|mut file| {
            file.write_all(&serde_json::to_vec(saved)?)?;
            file.sync_all()?;
            std::fs::rename(&temporary, &path)
        });
        if written.is_err() {
            let _ = std::fs::remove_file(&temporary);
        }
        written.with_context(|| veloce_i18n::t!("push.unwritable", path = path.display()))
    }

    /// Removes the subscriptions that `gone` designates.
    fn remove(&self, gone: impl Fn(&Subscription) -> bool) -> Result<()> {
        let _file = lock(&self.file);
        let Some(mut saved) = self.load()? else {
            return Ok(());
        };
        let before = saved.subscriptions.len();
        saved.subscriptions.retain(|s| !gone(s));
        if saved.subscriptions.len() != before {
            self.save(&saved)?;
        }
        Ok(())
    }

    /// A revoked device loses its subscription.
    pub fn forget(&self, device: i64) {
        if let Err(e) = self.remove(|s| s.device == device) {
            eprintln!("notifications: {e}");
        }
    }

    /// The saved settings, with a key made if there was none.
    fn ready(&self) -> Result<(Saved, webpush::Vapid)> {
        let mut saved = self.load()?.unwrap_or_default();
        if saved.key.is_empty() {
            let key = webpush::new_key().context("random generator unavailable")?;
            saved.key = webpush::encode(&key);
            self.save(&saved)?;
        }
        let vapid = webpush::decode(&saved.key)
            .and_then(|key| webpush::Vapid::new(&key))
            .with_context(|| {
                let path = self.global.join(FILE);
                veloce_i18n::t!("push.unreadable", path = path.display())
            })?;
        Ok((saved, vapid))
    }

    /// When a paired device was added; `None` once revoked or expired.
    fn devices(&self) -> Result<HashMap<i64, i64>> {
        let store = self.store.as_ref().context("no database")?;
        let devices = store.devices().map_err(anyhow::Error::msg)?;
        Ok(devices.into_iter().map(|d| (d.id, d.created_at)).collect())
    }

    /// The subscriptions of the devices still paired; the others are erased,
    /// whoever revoked them.
    fn current(&self) -> Result<Option<(Vec<Subscription>, webpush::Vapid)>> {
        if self.load()?.is_none_or(|s| s.subscriptions.is_empty()) {
            return Ok(None);
        }
        let devices = self.devices()?;
        self.remove(|s| devices.get(&s.device) != Some(&s.created))?;
        let _file = lock(&self.file);
        let (saved, vapid) = self.ready()?;
        Ok((!saved.subscriptions.is_empty()).then_some((saved.subscriptions, vapid)))
    }

    /// Whether a visible window shows this conversation now. Asked each time:
    /// a hidden tab or a locked phone does not answer.
    async fn watched(&self, conversation: i64) -> bool {
        let ask = self.next.fetch_add(1, Ordering::Relaxed);
        let answer = Arc::new(Notify::new());
        lock(&self.asked).insert(ask, answer.clone());
        let listening = self.notices.send(Notice::Presence { conversation, ask });
        let seen = listening.is_ok() && tokio::time::timeout(LOOK, answer.notified()).await.is_ok();
        lock(&self.asked).remove(&ask);
        seen
    }

    fn seen(&self, ask: u64) {
        if let Some(answer) = lock(&self.asked).get(&ask) {
            answer.notify_one();
        }
    }

    async fn tell(&self, event: Happened) {
        let (subscriptions, vapid) = match self.current() {
            Ok(Some(current)) => current,
            Ok(None) => return,
            Err(e) => return eprintln!("notifications: {e}"),
        };
        if self.watched(event.conversation).await {
            return;
        }
        let sends = subscriptions
            .iter()
            .map(|s| self.deliver(s, &vapid, &event));
        futures::future::join_all(sends).await;
    }

    async fn deliver(&self, to: &Subscription, vapid: &webpush::Vapid, event: &Happened) {
        let Some(push) = self.request(to, vapid, event) else {
            return eprintln!("notifications: device {}: unusable subscription", to.device);
        };
        match self.transport.post(push).await {
            Some(200..=299) => {}
            // The browser dropped this subscription.
            Some(404 | 410) => {
                let gone = |s: &Subscription| s.endpoint == to.endpoint;
                if let Err(e) = self.remove(gone) {
                    eprintln!("notifications: {e}");
                }
            }
            Some(status) => eprintln!("notifications: device {}: HTTP {status}", to.device),
            None => eprintln!("notifications: device {}: no answer", to.device),
        }
    }

    fn request(
        &self,
        to: &Subscription,
        vapid: &webpush::Vapid,
        event: &Happened,
    ) -> Option<send::Push> {
        let origin = send::endpoint(&to.endpoint)?.origin().ascii_serialization();
        // Nothing of what was written: the title of a conversation is taken
        // from its first message, so it is left out.
        let message = json!({
            "title": event.bot,
            "body": text(&to.lang, event.what),
            "conversation": event.conversation,
        });
        let body = webpush::encrypt(
            message.to_string().as_bytes(),
            &webpush::decode(&to.p256dh)?,
            &webpush::decode(&to.auth)?,
        )?;
        // Push services want a way to reach the sender.
        let subject = self
            .public_url
            .as_deref()
            .filter(|url| url.starts_with("https://"))
            .unwrap_or("mailto:veloce@example.com");
        let now = std::time::UNIX_EPOCH
            .elapsed()
            .unwrap_or_default()
            .as_secs();
        let authorization = vapid.authorization(&origin, subject, now + 12 * 3600)?;
        // A permission request is refused after ten minutes; all are urgent.
        let (ttl, urgency) = match event.what {
            Notable::Permission => (600, "high"),
            _ => (86_400, "high"),
        };
        Some(send::Push {
            endpoint: to.endpoint.clone(),
            headers: vec![
                ("authorization", authorization),
                ("content-encoding", "aes128gcm".into()),
                ("content-type", "application/octet-stream".into()),
                ("ttl", ttl.to_string()),
                ("urgency", urgency.into()),
                // Replaces the one still waiting for this conversation.
                ("topic", format!("conversation-{}", event.conversation)),
            ],
            body,
        })
    }

    /// `push.status`: what this device needs to know, and nothing of others.
    fn status(&self, device: Option<i64>, endpoint: Option<&str>, lang: &str) -> Result<Value> {
        let Some(device) = device else {
            return Ok(json!({"available": false, "key": null, "subscribed": false}));
        };
        let created = *self.devices()?.get(&device).context("unknown device")?;
        let _file = lock(&self.file);
        let (mut saved, vapid) = self.ready()?;
        let mine = saved.subscriptions.iter_mut().find(|s| {
            s.device == device && s.created == created && endpoint.is_some_and(|e| e == s.endpoint)
        });
        let subscribed = mine.is_some();
        // The notifications follow the language of the interface.
        if let Some(mine) = mine
            && mine.lang != lang
        {
            mine.lang = lang.to_owned();
            self.save(&saved)?;
        }
        Ok(json!({"available": true, "key": vapid.public(), "subscribed": subscribed}))
    }

    fn subscribe(&self, device: Option<i64>, p: &Params<'_>) -> Result<()> {
        let device = device.with_context(|| veloce_i18n::t!("push.not_paired"))?;
        let created = *self.devices()?.get(&device).context("unknown device")?;
        let endpoint = p.text("endpoint")?;
        ensure!(
            send::endpoint(endpoint).is_some(),
            veloce_i18n::t!("push.address")
        );
        let (p256dh, auth) = (p.text("p256dh")?, p.text("auth")?);
        let usable = webpush::decode(p256dh).zip(webpush::decode(auth));
        ensure!(
            usable.is_some_and(|(key, auth)| {
                auth.len() == 16 && webpush::encrypt(b"", &key, &auth).is_some()
            }),
            veloce_i18n::t!("push.keys")
        );
        let lang: String = p
            .optional_text("lang")?
            .unwrap_or("en")
            .chars()
            .take(3)
            .collect();
        let _file = lock(&self.file);
        let (mut saved, _) = self.ready()?;
        // One per device; a browser paired again keeps its address.
        saved
            .subscriptions
            .retain(|s| s.device != device && s.endpoint != endpoint);
        saved.subscriptions.push(Subscription {
            device,
            created,
            endpoint: endpoint.to_owned(),
            p256dh: p256dh.to_owned(),
            auth: auth.to_owned(),
            lang,
        });
        self.save(&saved)
    }
}

pub async fn call(client: &mut Client, method: &str, p: Params<'_>) -> Outcome {
    let push = client.server.push.clone();
    let device = client.device;
    match method {
        "push.status" => {
            let endpoint = p.optional_text("endpoint")?;
            let lang = p.optional_text("lang")?.unwrap_or("en");
            reply(push.status(device, endpoint, lang)?)
        }
        "push.subscribe" => {
            push.subscribe(device, &p)?;
            reply(Value::Null)
        }
        "push.unsubscribe" => {
            let device = device.with_context(|| veloce_i18n::t!("push.not_paired"))?;
            push.remove(|s| s.device == device)?;
            reply(Value::Null)
        }
        "push.seen" => {
            push.seen(u64::try_from(p.number("ask")?).context("`ask` is invalid")?);
            reply(Value::Null)
        }
        _ => unknown(method),
    }
}
