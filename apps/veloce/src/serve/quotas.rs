//! Global subscription quotas, read on request and refreshed when a turn ends.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{Mutex, broadcast};
use veloce_core::Config;
use veloce_core::config::ProviderKind;
use veloce_proto::{Conversation, ConversationState, QuotaProviderKind, QuotaStatus};

use super::rpc::{Client, Outcome, Params, reply, unknown};
use super::{Notice, Server};
use crate::quotas;

/// Implemented methods of this module, announced by `server.hello`.
pub const METHODS: &[&str] = &["quotas.get"];

/// One Go collection at a time (Vibe readings are shared by `Allowances`); a request arriving meanwhile makes one follow.
#[derive(Default)]
pub struct Refresh {
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    running: bool,
    again: bool,
}

impl Refresh {
    /// Runs `collect` now, or once more after the current collection. Returns
    /// false when this caller only marked the trailing refresh.
    async fn run(&self, collect: &impl Fn() -> futures::future::BoxFuture<'static, ()>) -> bool {
        {
            let mut state = self.state.lock().await;
            if state.running {
                state.again = true;
                return false;
            }
            state.running = true;
        }
        loop {
            collect().await;
            let mut state = self.state.lock().await;
            if !state.again {
                state.running = false;
                return true;
            }
            state.again = false;
        }
    }
}

pub async fn call(client: &mut Client, method: &str, _p: Params<'_>) -> Outcome {
    let server = client.server.clone();
    match method {
        "quotas.get" => {
            // Like the Vibe allowance, a network reading never holds the RPC.
            // The answer is the last snapshot; the notification carries the new one.
            tokio::spawn(refresh(server.clone()));
            reply(snapshot(&server))
        }
        _ => unknown(method),
    }
}

/// The providers that a bot runs on, or that a conversation chose instead. The
/// built-in declarations are always there: without this, everyone would see
/// limits of plans they do not have, and a key of OpenCode Zen (the same
/// variable) would be sent to ask for Go's.
fn in_use(config: &Config, conversations: Vec<Conversation>) -> BTreeSet<String> {
    let bots = config.bots.values().map(|bot| bot.provider.clone());
    let chosen = conversations.into_iter().filter_map(|c| c.provider);
    bots.chain(chosen).collect()
}

/// The Claude Code, OpenCode Go and Mistral Vibe providers in use. A provider without a
/// successful reading is present with no windows: the UI says « unavailable ».
fn snapshot(server: &Server) -> Vec<QuotaStatus> {
    let Ok(config) = server.hub.team().config() else {
        return Vec::new();
    };
    let used = in_use(&config, server.hub.conversations().unwrap_or_default());
    config
        .providers
        .iter()
        .filter(|(name, _)| used.contains(*name))
        .filter_map(|(name, provider)| {
            let kind = match provider.kind {
                ProviderKind::ClaudeCode => QuotaProviderKind::ClaudeCode,
                ProviderKind::MistralVibe => QuotaProviderKind::MistralVibe,
                // OpenCode Go is eligible only as the exact built-in
                // declaration. Its custom base URL is never used for a key.
                ProviderKind::OpenAi if quotas::eligible(name, provider) => {
                    QuotaProviderKind::OpencodeGo
                }
                _ => return None,
            };
            Some(
                server
                    .hub
                    .team()
                    .quotas
                    .get(name, kind)
                    .unwrap_or(QuotaStatus {
                        provider: name.clone(),
                        kind,
                        windows: Vec::new(),
                        updated_at: None,
                    }),
            )
        })
        .collect()
}

/// Collects the Go provider if it is in use, then tells all connections the new
/// snapshot. Failures keep the last good value; nothing is fabricated.
async fn collect(server: Arc<Server>) {
    let Ok(config) = server.hub.team().config() else {
        return;
    };
    let client = reqwest::Client::builder()
        .user_agent(concat!("veloce/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(10))
        .build();
    let Ok(client) = client else {
        return;
    };
    let used = in_use(&config, server.hub.conversations().unwrap_or_default());
    for (name, provider) in &config.providers {
        if !used.contains(name) {
            continue;
        }
        quotas::collect(&client, name, provider, &server.hub.team().quotas).await;
    }
    // A client that asked must get an answer even when every reading failed.
    // The previous good values stay in the snapshot.
    tell(&server);
}

/// Reads the Vibe subscriptions in use, and tells all connections after each
/// new reading. Apart from [`collect`]: a slow `vibe-acp` does not hold Go.
async fn collect_vibe(server: Arc<Server>) {
    let team = server.hub.team();
    let Ok(config) = team.config() else {
        return;
    };
    let used = in_use(&config, server.hub.conversations().unwrap_or_default());
    for (name, provider) in &config.providers {
        if !used.contains(name) {
            continue;
        }
        let (allowances, global) = (&server.allowances, &team.global);
        if quotas::collect_vibe(allowances, name, provider, global, &team.quotas).await {
            tell(&server);
        }
    }
}

/// Sends the last readings to all connections; reads nothing.
pub fn tell(server: &Server) {
    let _ = server.notices.send(Notice::Quotas(snapshot(server)));
}

async fn refresh(server: Arc<Server>) {
    tokio::spawn(collect_vibe(server.clone()));
    let gate = server.quotas.clone();
    let collect = || -> futures::future::BoxFuture<'static, ()> {
        let server = server.clone();
        Box::pin(async move { collect(server).await })
    };
    gate.run(&collect).await;
}

/// Refreshes on a real transition to idle, never on the initial state or on
/// every repeated idle notification. Lagged notifications only resynchronize
/// the local previous states; they do not invent a turn end.
pub fn watch(server: &Arc<Server>) {
    let mut changes = server.hub.watch();
    let server = server.clone();
    tokio::spawn(async move {
        let mut previous = activity(&server);
        loop {
            let change = match changes.recv().await {
                Ok(change) => change,
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    previous = activity(&server);
                    continue;
                }
                Err(broadcast::error::RecvError::Closed) => return,
            };
            if turn_ended(&mut previous, change.conversation, change.state) {
                tell(&server);
                tokio::spawn(refresh(server.clone()));
            }
        }
    });
}

fn activity(server: &Server) -> BTreeMap<i64, ConversationState> {
    server
        .hub
        .activity()
        .into_iter()
        .map(|a| (a.conversation, a.state))
        .collect()
}

/// Only a known, non-idle conversation becoming idle ends a turn. An initial
/// idle, a repeated idle, or an unknown conversation does not trigger a read.
fn turn_ended(
    previous: &mut BTreeMap<i64, ConversationState>,
    conversation: i64,
    state: ConversationState,
) -> bool {
    let before = previous.insert(conversation, state);
    state == ConversationState::Idle && before.is_some_and(|old| old != ConversationState::Idle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_providers_of_bots_and_conversations_are_in_use() {
        let home = std::env::temp_dir().join(format!("veloce-quotas-use-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join("bots")).unwrap();
        std::fs::write(
            home.join("bots/a.toml"),
            "name='a'\nprovider='claude-code'\nmodel='haiku'\n",
        )
        .unwrap();
        let config = Config::load(&home, None).unwrap();
        std::fs::remove_dir_all(&home).unwrap();
        assert!(config.providers.contains_key("opencode-go"));
        let conversation = |more: serde_json::Value| -> Conversation {
            let mut c = serde_json::json!({"id": 1, "bot": "a", "folder": null, "title": ""});
            c.as_object_mut()
                .unwrap()
                .extend(more.as_object().unwrap().clone());
            serde_json::from_value(c).unwrap()
        };
        let plain = conversation(serde_json::json!({}));
        let used = in_use(&config, vec![plain]);
        assert_eq!(used, BTreeSet::from(["claude-code".to_owned()]));
        let chosen = conversation(serde_json::json!({"provider": "opencode-go", "model": "m"}));
        assert!(in_use(&config, vec![chosen]).contains("opencode-go"));
    }

    #[test]
    fn only_a_real_transition_to_idle_ends_a_turn() {
        let mut previous = BTreeMap::new();
        assert!(!turn_ended(&mut previous, 1, ConversationState::Idle));
        assert!(!turn_ended(&mut previous, 1, ConversationState::Idle));
        assert!(!turn_ended(&mut previous, 1, ConversationState::Running));
        assert!(turn_ended(&mut previous, 1, ConversationState::Idle));
        assert!(!turn_ended(&mut previous, 1, ConversationState::Idle));
        assert!(!turn_ended(&mut previous, 2, ConversationState::Idle));
        assert!(!turn_ended(&mut previous, 1, ConversationState::Permission));
        assert!(turn_ended(&mut previous, 1, ConversationState::Idle));
    }

    #[tokio::test]
    async fn a_vibe_bot_is_shown_unavailable_then_with_its_reading() {
        use crate::providers::tests::{fake_vibe, sign_vibe_in, vibe_runs};
        use veloce_core::Team;
        use veloce_core::hub::Hub;
        use veloce_proto::QuotaWindowKind;

        let dir =
            std::env::temp_dir().join(format!("veloce-quotas-vibe-hud-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("bots")).unwrap();
        let vibe = fake_vibe(&dir, "Vibe plan: 7% used, resets on 22 Jan 2099.");
        let config = format!(
            "[providers.mistral-vibe]\nkind='mistral-vibe'\ncommand='{}'\n",
            vibe.display()
        );
        std::fs::write(dir.join("config.toml"), config).unwrap();
        std::fs::write(
            dir.join("bots/a.toml"),
            "name='a'\nprovider='mistral-vibe'\nmodel='m'\n",
        )
        .unwrap();
        let mut team = Team::new(dir.clone(), None, None);
        team.open_store().unwrap();
        let mut server = Server::new(Arc::new(Hub::new(team)), "t".into(), None, None).unwrap();
        // Never the real home of Vibe.
        Arc::get_mut(&mut server).unwrap().allowances = Arc::new(
            crate::providers::Allowances::new(sign_vibe_in(&dir), Duration::from_secs(600)),
        );

        let before = snapshot(&server);
        assert_eq!(before.len(), 1, "{before:?}");
        assert_eq!(before[0].kind, QuotaProviderKind::MistralVibe);
        assert!(before[0].windows.is_empty() && before[0].updated_at.is_none());

        let mut notices = server.notices.subscribe();
        collect_vibe(server.clone()).await;
        let Ok(Notice::Quotas(sent)) = notices.try_recv() else {
            panic!("no quotas notice");
        };
        assert_eq!(sent, snapshot(&server));
        assert_eq!(sent[0].windows[0].kind, QuotaWindowKind::Monthly);
        assert_eq!(sent[0].windows[0].used_percent, 7.0);

        // Within the delay: nothing is read again.
        collect_vibe(server.clone()).await;
        assert_eq!(vibe_runs(&dir), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn simultaneous_refreshes_are_coalesced_with_one_trailing_run() {
        let gate = Refresh::default();
        let runs = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = runs.clone();
        let collect = move || {
            let count = count.clone();
            Box::pin(async move {
                count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                tokio::task::yield_now().await;
            }) as futures::future::BoxFuture<'static, ()>
        };
        let (a, b) = tokio::join!(gate.run(&collect), gate.run(&collect));
        assert!(!(a && b), "only the caller that ran may report true");
        assert_eq!(runs.load(std::sync::atomic::Ordering::SeqCst), 2);
        assert!(gate.run(&collect).await);
        assert_eq!(runs.load(std::sync::atomic::Ordering::SeqCst), 3);
    }
}
