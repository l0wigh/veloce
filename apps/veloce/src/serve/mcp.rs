//! Sign-in to the MCP servers by OAuth: the `mcp.oauth.*` methods and the
//! return route `GET /api/mcp/oauth/callback`.
//!
//! The provider sends the human's browser back to that route, without a
//! Veloce cookie or token (it is another site that navigates): the `state` is
//! the only proof. It is random, held in memory only, good once, for ten
//! minutes, for one server, and the route does the same checks as
//! `mcp.oauth.paste`, the way out when the browser cannot reach this server.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::anyhow;
use serde_json::{Value, json};
use veloce_i18n::t;
use veloce_mcp::{OAuthState, Pending, Revocation, Status};

use super::rpc::{Client, Outcome, Params, reply, unknown};
use super::{Notice, Server};

/// Implemented methods of this module, announced by `server.hello`.
pub const METHODS: &[&str] = &[
    "mcp.list",
    "mcp.get",
    "mcp.save",
    "mcp.test",
    "mcp.delete",
    "mcp.enable",
    "mcp.oauth.start",
    "mcp.oauth.logout",
    "mcp.oauth.paste",
];

/// Longest wait for `mcp.test`, the start of the server included.
pub(super) const TEST_TIMEOUT: Duration = Duration::from_secs(20);
/// Characters of a tool description shown by `mcp.test`.
pub(super) const TEST_DESCRIPTION: usize = 200;

/// Where the provider sends the human back, after the address of the server.
pub const CALLBACK: &str = "/api/mcp/oauth/callback";

/// Time to sign in at the provider.
const TTL: Duration = Duration::from_secs(10 * 60);
/// Sign-ins under way, all servers together.
const MAX_PENDING: usize = 16;
/// Longest address given to `mcp.oauth.paste`.
const MAX_PASTE: usize = 4096;

struct Entry<P> {
    server: String,
    /// What was true at `start`: if the configuration changed since, the
    /// sign-in is refused.
    url: String,
    redirect_uri: String,
    created: Instant,
    pending: P,
}

/// The `state`s of the sign-ins under way. Nothing is written to disk: a
/// restart of Veloce empties it.
pub struct StateStore<P = Pending> {
    entries: Mutex<HashMap<String, Entry<P>>>,
}

impl<P> Default for StateStore<P> {
    fn default() -> Self {
        Self {
            entries: Mutex::new(HashMap::new()),
        }
    }
}

impl<P> StateStore<P> {
    fn purge(entries: &mut HashMap<String, Entry<P>>, now: Instant) {
        entries.retain(|_, e| now.saturating_duration_since(e.created) < TTL);
    }

    /// One sign-in per server: a new one replaces the old one.
    fn insert(
        &self,
        now: Instant,
        state: String,
        server: &str,
        url: &str,
        redirect_uri: &str,
        pending: P,
    ) -> Result<(), ()> {
        let mut entries = self.entries.lock().unwrap();
        Self::purge(&mut entries, now);
        entries.retain(|_, e| e.server != server);
        if entries.len() >= MAX_PENDING {
            return Err(());
        }
        entries.insert(
            state,
            Entry {
                server: server.to_owned(),
                url: url.to_owned(),
                redirect_uri: redirect_uri.to_owned(),
                created: now,
                pending,
            },
        );
        Ok(())
    }

    /// Removes the `state` at its first reading, whatever comes of it.
    fn take(&self, now: Instant, state: &str) -> Option<Entry<P>> {
        let mut entries = self.entries.lock().unwrap();
        Self::purge(&mut entries, now);
        entries.remove(state)
    }

    /// For the tests: every sign-in under way started `by` earlier.
    #[cfg(test)]
    pub(super) fn backdate(&self, by: Duration) {
        for entry in self.entries.lock().unwrap().values_mut() {
            entry.created -= by;
        }
    }

    pub(super) fn forget(&self, server: &str) {
        self.entries
            .lock()
            .unwrap()
            .retain(|_, e| e.server != server);
    }
}

/// What the human's return, or their paste, led to.
#[derive(Debug, PartialEq, Eq)]
pub enum Done {
    Connected(String),
    /// The human refused at the provider.
    Denied(String),
    /// The `state` is absent, unknown, expired, replayed, of another server,
    /// or the configuration changed: all alike, nothing was exchanged.
    Invalid,
    /// The provider refused the exchange: the short cause, without secret.
    Failed(String, String),
}

/// The parameters of the return, decoded.
#[derive(Default)]
pub struct Back {
    code: Option<String>,
    state: Option<String>,
    iss: Option<String>,
    error: Option<String>,
}

impl Back {
    pub fn parse(query: &str) -> Self {
        let mut back = Self::default();
        for pair in query.split('&') {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            let slot = match key {
                "code" => &mut back.code,
                "state" => &mut back.state,
                "iss" => &mut back.iss,
                "error" => &mut back.error,
                _ => continue,
            };
            if slot.is_none() {
                *slot = Some(super::http::percent_decode(&value.replace('+', " ")));
            }
        }
        back
    }
}

/// The address the provider must send the human back to, and whether it is
/// only this machine's (no `public_url`: the human then has to paste).
fn redirect(server: &Server) -> Option<(String, bool)> {
    match (&server.public_url, server.address) {
        (Some(public), _) => Some((
            format!("{}{CALLBACK}", public.trim().trim_end_matches('/')),
            false,
        )),
        (None, Some(address)) => Some((
            format!("http://localhost:{}{CALLBACK}", address.port()),
            true,
        )),
        (None, None) => None,
    }
}

fn describe(state: OAuthState) -> Value {
    match state {
        OAuthState::Connected { expires_at, scopes } => {
            json!({"connected": true, "expires_at": expires_at, "scopes": scopes})
        }
        OAuthState::Reconnect => json!({"connected": false, "reconnect": true}),
        OAuthState::NotConnected => json!({"connected": false, "reconnect": false}),
    }
}

/// Where one server stands, as the interface shows it (`mcp.list` entries and
/// the `mcp.state` notification). `state` is one of `idle`, `starting`,
/// `ready`, `failed`, `not_connected` and `reconnect` (OAuth, signed out or
/// refused), `deleted`. `tools` and `tokens` are known when it is ready.
pub async fn state_of(server: &Server, name: &str) -> Value {
    let team = server.hub.team();
    let config = team.config().ok();
    let Some(declared) = config.as_ref().and_then(|c| c.mcp.get(name)) else {
        return json!({"name": name, "state": "deleted", "tools": null, "tokens": null,
                      "error": null, "oauth": null});
    };
    let (spec, _) = team.mcp_spec(name, declared);
    let oauth = spec
        .oauth
        .is_some()
        .then(|| describe(team.mcp.oauth_state(&spec)));
    let status = team.mcp.status(name).await;
    let signed_out = match (&spec.oauth, team.mcp.oauth_state(&spec)) {
        (Some(_), OAuthState::NotConnected) => Some("not_connected"),
        (Some(_), OAuthState::Reconnect) => Some("reconnect"),
        _ => None,
    };
    let (state, tools, tokens, error) = match (signed_out, status) {
        (Some(state), _) => (state, None, None, None),
        (None, Status::Idle) => ("idle", None, None, None),
        (None, Status::Starting) => ("starting", None, None, None),
        (None, Status::Ready { tools, tokens }) => ("ready", Some(tools), Some(tokens), None),
        (None, Status::Failed(error)) => ("failed", None, None, Some(error)),
    };
    json!({"name": name, "state": state, "tools": tools, "tokens": tokens,
           "error": error, "oauth": oauth})
}

/// Tells every window where a server stands. `result` is what a sign-in has
/// just come to (`connected`, `denied`, `failed`, `signed_out`).
pub async fn announce(server: &Server, name: &str, result: Option<&str>) {
    let mut state = state_of(server, name).await;
    if let (Some(result), Some(map)) = (result, state.as_object_mut()) {
        map.insert("result".into(), json!(result));
    }
    // Nobody listening is not an error.
    let _ = server.notices.send(Notice::McpState(state));
}

/// Tells the windows each time the manager starts, loses or lists a server.
pub fn watch(server: &Arc<Server>) {
    let Ok(runtime) = tokio::runtime::Handle::try_current() else {
        return;
    };
    let (sender, mut names) = tokio::sync::mpsc::unbounded_channel::<String>();
    server
        .hub
        .team()
        .mcp
        .on_change(move |name| drop(sender.send(name.to_owned())));
    let weak = Arc::downgrade(server);
    runtime.spawn(async move {
        while let Some(name) = names.recv().await {
            let Some(server) = weak.upgrade() else { break };
            announce(&server, &name, None).await;
        }
    });
}

/// The return of the provider, by the route or by `paste`. `only` is the
/// server the human says it is for, when they say it.
pub async fn complete(server: &Arc<Server>, only: Option<&str>, back: &Back) -> Done {
    let Some(state) = back.state.as_deref() else {
        return Done::Invalid;
    };
    // Consumed here, before anything else is looked at.
    let Some(entry) = server.oauth.take(Instant::now(), state) else {
        return Done::Invalid;
    };
    if only.is_some_and(|name| name != entry.server) {
        return Done::Invalid;
    }
    let team = server.hub.team();
    let name = entry.server.clone();
    let Ok(spec) = team.oauth_server(&name) else {
        return Done::Invalid;
    };
    let same = spec.url.as_deref() == Some(entry.url.as_str())
        && redirect(server).is_some_and(|(uri, _)| uri == entry.redirect_uri);
    if !same {
        return Done::Invalid;
    }
    if back.error.is_some() {
        // What the provider says of it is not shown nor kept.
        eprintln!("oauth {name}: refused at the provider");
        announce(server, &name, Some("denied")).await;
        return Done::Denied(name);
    }
    let Some(code) = back.code.as_deref().filter(|c| !c.is_empty()) else {
        return Done::Invalid;
    };
    match entry.pending.finish(code, state, back.iss.as_deref()).await {
        Ok(()) => {
            // What was running keeps the old tokens: it starts again with the new ones.
            team.mcp.stop(&name).await;
            eprintln!("oauth {name}: connected");
            announce(server, &name, Some("connected")).await;
            Done::Connected(name)
        }
        Err(cause) => {
            eprintln!("oauth {name}: {cause}");
            announce(server, &name, Some("failed")).await;
            Done::Failed(name, cause)
        }
    }
}

fn escape(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '&' => "&amp;".to_owned(),
            '<' => "&lt;".to_owned(),
            '>' => "&gt;".to_owned(),
            '"' => "&quot;".to_owned(),
            '\'' => "&#39;".to_owned(),
            c => c.to_string(),
        })
        .collect()
}

/// The page of the route: a fixed text, the name of the server taken from the
/// configuration, and nothing of the request, neither code nor provider text.
pub fn page(result: &Done) -> (u16, String) {
    let (status, text) = match result {
        Done::Connected(name) => (200, t!("web.oauth.done", name = name)),
        Done::Denied(name) => (200, t!("web.oauth.denied", name = name)),
        Done::Invalid => (400, t!("web.oauth.invalid")),
        Done::Failed(name, _) => (502, t!("web.oauth.failed", name = name)),
    };
    let html = format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>Veloce</title></head>\
         <body><p>{}</p></body></html>",
        escape(&text)
    );
    (status, html)
}

pub async fn call(client: &mut Client, method: &str, p: Params<'_>) -> Outcome {
    let server = client.server.clone();
    if let Some(outcome) = super::mcp_servers::call(&server, method, Params(p.0)).await {
        return outcome;
    }
    match method {
        "mcp.oauth.start" => start(&server, p.text("name")?).await,
        "mcp.oauth.logout" => logout(&server, p.text("name")?).await,
        "mcp.oauth.paste" => paste(&server, p.text("name")?, p.text("url")?).await,
        _ => unknown(method),
    }
}

async fn start(server: &Arc<Server>, name: &str) -> Outcome {
    let team = server.hub.team();
    let spec = team.oauth_server(name).map_err(|e| anyhow!(e))?;
    let (redirect_uri, paste) =
        redirect(server).ok_or_else(|| anyhow!(t!("web.oauth.no_address")))?;
    let pending = team
        .mcp
        .authorize(&spec, &redirect_uri)
        .await
        .map_err(|e| anyhow!(e))?;
    let (url, state) = (pending.url.clone(), pending.state.clone());
    let server_url = spec.url.clone().unwrap_or_default();
    server
        .oauth
        .insert(
            Instant::now(),
            state,
            name,
            &server_url,
            &redirect_uri,
            pending,
        )
        .map_err(|()| anyhow!(t!("web.oauth.too_many")))?;
    reply(json!({"authorize_url": url, "redirect_uri": redirect_uri, "paste": paste}))
}

async fn logout(server: &Arc<Server>, name: &str) -> Outcome {
    let team = server.hub.team();
    let spec = team.oauth_server(name).map_err(|e| anyhow!(e))?;
    server.oauth.forget(name);
    let revocation = team.mcp.logout(&spec).await;
    eprintln!("oauth {name}: signed out");
    announce(server, name, Some("signed_out")).await;
    reply(match revocation {
        Revocation::Done => json!({"revocation": "done"}),
        Revocation::Unsupported => json!({"revocation": "unsupported"}),
        Revocation::Failed(why) => {
            json!({"revocation": "failed", "message": t!("web.oauth.revoke_failed", why = why)})
        }
    })
}

/// The human copies the address their browser was sent back to, when it
/// could not reach this server. The same checks as the route.
async fn paste(server: &Arc<Server>, name: &str, text: &str) -> Outcome {
    let bad = || anyhow!(t!("web.oauth.bad_paste"));
    let text = text.trim();
    if text.len() > MAX_PASTE {
        return Err(bad().into());
    }
    let uri: hyper::Uri = text.parse().map_err(|_| bad())?;
    let web = matches!(uri.scheme_str(), Some("http" | "https"));
    if !web || uri.path() != CALLBACK {
        return Err(bad().into());
    }
    let back = Back::parse(uri.query().ok_or_else(bad)?);
    match complete(server, Some(name), &back).await {
        Done::Connected(_) => {
            let spec = server
                .hub
                .team()
                .oauth_server(name)
                .map_err(|e| anyhow!(e))?;
            reply(json!({"oauth": describe(server.hub.team().mcp.oauth_state(&spec))}))
        }
        Done::Denied(_) => Err(anyhow!(t!("web.oauth.denied_rpc")).into()),
        Done::Invalid => Err(anyhow!(t!("web.oauth.invalid")).into()),
        Done::Failed(_, cause) => Err(anyhow!(cause).into()),
    }
}

#[cfg(test)]
mod store_tests {
    use super::*;

    fn put(store: &StateStore<()>, now: Instant, state: &str, server: &str) -> Result<(), ()> {
        store.insert(now, state.to_owned(), server, "u", "r", ())
    }

    #[test]
    fn a_state_is_good_once() {
        let (store, now) = (StateStore::<()>::default(), Instant::now());
        put(&store, now, "s1", "a").unwrap();
        assert!(store.take(now, "s1").is_some());
        assert!(store.take(now, "s1").is_none());
        assert!(store.take(now, "unknown").is_none());
    }

    #[test]
    fn a_state_lasts_ten_minutes() {
        let (store, now) = (StateStore::<()>::default(), Instant::now());
        put(&store, now, "s1", "a").unwrap();
        put(&store, now, "s2", "b").unwrap();
        let almost = now + TTL - Duration::from_secs(1);
        assert!(store.take(almost, "s1").is_some());
        assert!(store.take(now + TTL, "s2").is_none());
    }

    #[test]
    fn a_new_start_replaces_the_old_one_of_the_same_server() {
        let (store, now) = (StateStore::<()>::default(), Instant::now());
        put(&store, now, "old", "a").unwrap();
        put(&store, now, "new", "a").unwrap();
        assert!(store.take(now, "old").is_none());
        assert!(store.take(now, "new").is_some());
    }

    #[test]
    fn sixteen_at_most_and_the_expired_make_room() {
        let (store, now) = (StateStore::<()>::default(), Instant::now());
        for n in 0..MAX_PENDING {
            put(&store, now, &format!("s{n}"), &format!("srv{n}")).unwrap();
        }
        assert!(put(&store, now, "more", "other").is_err());
        assert!(put(&store, now + TTL, "more", "other").is_ok());
    }

    #[test]
    fn the_page_reflects_nothing_of_the_request() {
        let (_, html) = page(&Done::Failed("a<b".into(), "code=SECRET".into()));
        assert!(html.contains("a&lt;b") && !html.contains("SECRET"));
        let back = Back::parse("code=SECRET&state=S&error=%3Cscript%3E");
        assert_eq!(back.code.as_deref(), Some("SECRET"));
        assert_eq!(back.error.as_deref(), Some("<script>"));
        let (_, html) = page(&Done::Invalid);
        assert!(!html.contains("SECRET") && !html.contains("<script>"));
    }
}
