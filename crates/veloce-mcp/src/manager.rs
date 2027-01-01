//! The running servers: started on demand, shared, stopped when idle.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rmcp::ServiceExt;
use rmcp::handler::client::ClientHandler;
use rmcp::model::ClientConfig;
use rmcp::service::{Peer, RoleClient, RunningService};
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use rmcp::transport::{StreamableHttpClientTransport, TokioChildProcess};
use serde_json::Value;
use tokio::io::AsyncReadExt;
use tokio::process::Command;
use tokio::sync::Mutex as AsyncMutex;

use crate::ServerSpec;
use crate::names::name_all;
use crate::tool::McpTool;

/// How much of what a server writes on its error output is kept to explain a
/// start that failed.
const STDERR_KEPT: usize = 2_000;
/// Characters kept of a tool description: what a server writes there is sent
/// to the model, and to the judge, at every turn.
pub const DESCRIPTION_MAX: usize = 1_000;
/// Longest wait for a server to stop by itself before it is left to the kill.
const CLOSE_WAIT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy)]
pub struct Options {
    /// Longest start of a server (the handshake included).
    pub start_timeout: Duration,
    /// A server nobody called for this long is stopped.
    pub idle: Duration,
    /// After a failed start with the same configuration, wait this long before
    /// trying again.
    pub retry_after: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            start_timeout: Duration::from_secs(15),
            idle: Duration::from_secs(600),
            retry_after: Duration::from_secs(60),
        }
    }
}

/// The tools a server offers right now.
pub struct Listing {
    /// Name and version the server gave at its start.
    pub server: Option<(String, String)>,
    pub tools: Vec<McpTool>,
    /// Tools set aside (name already taken), to show in `doctor` and tests.
    pub warnings: Vec<String>,
}

impl Listing {
    /// A rough count of the tokens the tools cost the model at each turn
    /// (four characters to a token): name, description and schema.
    pub fn tokens(&self) -> usize {
        use veloce_tools::Tool;
        self.tools
            .iter()
            .map(|tool| {
                let def = tool.def();
                (def.name.len() + def.description.len() + def.schema.to_string().len()).div_ceil(4)
            })
            .sum()
    }
}

/// Where a server stands, for the interface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// Not started (never, or stopped).
    Idle,
    /// Being started right now.
    Starting,
    /// Running; what its last listing showed.
    Ready { tools: usize, tokens: usize },
    /// The last start failed: the reason, worded for the human.
    Failed(String),
}

/// Called with the name of a server whenever its state changes.
type Observer = Arc<dyn Fn(&str) + Send + Sync>;

/// Gives the value of a variable named in `env_from`.
type Secrets = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

/// One server per `(name, folder)`.
type Key = (String, PathBuf);

struct Handler;

impl ClientHandler for Handler {
    // Nothing is declared: no sampling, no roots, no elicitation. Tools only.
    fn get_info(&self) -> ClientConfig {
        let mut info = ClientConfig::default();
        info.client_info.name = "veloce".into();
        info.client_info.version = env!("CARGO_PKG_VERSION").into();
        info
    }
}

struct Conn {
    peer: Peer<RoleClient>,
    service: AsyncMutex<RunningService<RoleClient, Handler>>,
    last_used: Mutex<Instant>,
    in_flight: AtomicUsize,
    /// Process of the server, for the tests.
    pid: Option<u32>,
}

impl Conn {
    fn touch(&self) {
        *self.last_used.lock().unwrap() = Instant::now();
    }

    async fn close(&self) {
        let _ = self
            .service
            .lock()
            .await
            .close_with_timeout(CLOSE_WAIT)
            .await;
    }
}

/// A call in progress: the server is not stopped for idleness meanwhile.
pub(crate) struct InFlight(Arc<Conn>);

impl InFlight {
    pub(crate) fn peer(&self) -> &Peer<RoleClient> {
        &self.0.peer
    }
}

impl Drop for InFlight {
    fn drop(&mut self) {
        self.0.touch();
        self.0.in_flight.fetch_sub(1, Ordering::SeqCst);
    }
}

#[derive(Default)]
struct State {
    conn: Option<Arc<Conn>>,
    /// What `conn` was started with, or what failed last.
    spec: Option<ServerSpec>,
    failed: Option<(Instant, String)>,
}

#[derive(Default)]
struct Slot {
    state: AsyncMutex<State>,
}

struct Inner {
    options: Options,
    /// Folder of the tokens of OAuth servers (`<name>.json`).
    oauth_dir: Option<PathBuf>,
    secrets: Secrets,
    slots: Mutex<HashMap<Key, Arc<Slot>>>,
    reaper: AtomicBool,
    /// What the last listing of each server showed: `(tools, tokens)`.
    listed: Mutex<HashMap<String, (usize, usize)>>,
    observer: Mutex<Option<Observer>>,
}

#[derive(Clone)]
pub struct Manager {
    inner: Arc<Inner>,
}

impl Manager {
    /// `secrets` gives the value of the variables named in `env_from`.
    pub fn new(
        options: Options,
        secrets: impl Fn(&str) -> Option<String> + Send + Sync + 'static,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                options,
                oauth_dir: None,
                secrets: Arc::new(secrets),
                slots: Mutex::new(HashMap::new()),
                reaper: AtomicBool::new(false),
                listed: Mutex::new(HashMap::new()),
                observer: Mutex::new(None),
            }),
        }
    }

    /// Where the tokens of the OAuth servers are kept. Call it before any use.
    pub fn with_oauth_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        Arc::get_mut(&mut self.inner)
            .expect("set the folder before the manager is shared")
            .oauth_dir = Some(dir.into());
        self
    }

    /// A manager that reads the environment of Veloce.
    pub fn from_env(options: Options) -> Self {
        Self::new(options, |name| std::env::var(name).ok())
    }

    /// The tools of `spec`, starting the server in `dir` if it is not running.
    /// Errors are one line fit for the human ("server github unavailable: …").
    pub async fn tools(&self, spec: &ServerSpec, dir: &Path) -> Result<Listing, String> {
        let filters = spec.filters().map_err(|e| format!("{}: {e}", spec.name))?;
        let guard = self.begin(spec, dir).await?;
        let server = guard.peer().peer_info().and_then(|info| {
            let server = info.server_info.as_ref()?;
            Some((server.name.clone(), server.version.clone()))
        });
        // Read at the start of every turn: a server that never answers would hold them all.
        let listed = tokio::time::timeout(spec.timeout, guard.peer().list_all_tools()).await;
        let Ok(listed) = listed else {
            let waited = spec.timeout.as_secs();
            let error = format!("{}: no list of tools after {waited} s", spec.name);
            let conn = guard.0.clone();
            drop(guard);
            self.give_up(spec, dir, &conn, &error).await;
            return Err(error);
        };
        drop(guard);
        let listed = match listed {
            Ok(listed) => listed,
            Err(e) => {
                // As for a call: "to reconnect" until the human signs in again.
                if spec.oauth.is_some() && crate::is_refusal(&e) {
                    self.lost_sign_in(spec).await;
                }
                return Err(format!("{}: {}", spec.name, crate::http_error(spec, &e)));
            }
        };
        let wanted: Vec<&rmcp::model::Tool> = listed
            .iter()
            .filter(|t| spec.lets_through(&filters, &t.name))
            .collect();
        let named = name_all(&spec.name, wanted.iter().map(|t| t.name.as_ref()));
        let tools = named
            .kept
            .into_iter()
            .filter_map(|(name, original)| {
                let tool = wanted.iter().find(|t| t.name == original.as_str())?;
                Some(McpTool {
                    manager: self.clone(),
                    spec: spec.clone(),
                    dir: dir.to_path_buf(),
                    name,
                    original,
                    description: tool
                        .description
                        .as_deref()
                        .or(tool.title.as_deref())
                        .unwrap_or_default()
                        .chars()
                        .take(DESCRIPTION_MAX)
                        .collect(),
                    schema: Value::Object((*tool.input_schema).clone()),
                    read_only: tool
                        .annotations
                        .as_ref()
                        .is_some_and(|a| a.read_only_hint == Some(true)),
                })
            })
            .collect();
        let listing = Listing {
            server,
            tools,
            warnings: named.warnings,
        };
        let counts = (listing.tools.len(), listing.tokens());
        let changed = self
            .inner
            .listed
            .lock()
            .unwrap()
            .insert(spec.name.clone(), counts)
            != Some(counts);
        if changed {
            self.changed(&spec.name);
        }
        Ok(listing)
    }

    /// Stops `conn`, which no longer answers: kept, every turn would wait for
    /// it again. As after a failed start, it is not tried again at once. Left
    /// alone if it works for somebody else: it may only be busy.
    async fn give_up(&self, spec: &ServerSpec, dir: &Path, conn: &Arc<Conn>, error: &str) {
        let slot = self.slot(spec, dir);
        let mut state = slot.state.lock().await;
        let current = state.conn.as_ref().is_some_and(|c| Arc::ptr_eq(c, conn));
        if !current || conn.in_flight.load(Ordering::SeqCst) > 0 {
            return;
        }
        state.conn = None;
        state.failed = Some((Instant::now(), error.to_string()));
        drop(state);
        // It may take its time to stop: nobody waits for it.
        let conn = conn.clone();
        tokio::spawn(async move { conn.close().await });
        self.changed(&spec.name);
    }

    /// The slot of `(spec, dir)`: one client per HTTP server, whatever the folder.
    fn slot(&self, spec: &ServerSpec, dir: &Path) -> Arc<Slot> {
        let dir = if spec.url.is_some() {
            Path::new("")
        } else {
            dir
        };
        let key = (spec.name.clone(), dir.to_path_buf());
        let mut slots = self.inner.slots.lock().unwrap();
        slots.entry(key).or_default().clone()
    }

    /// The server of `(spec, dir)`, started if needed, marked as in use.
    pub(crate) async fn begin(&self, spec: &ServerSpec, dir: &Path) -> Result<InFlight, String> {
        let slot = self.slot(spec, dir);
        // The lock is held during the start: concurrent callers share one process.
        let mut state = slot.state.lock().await;
        if let Some(conn) = &state.conn {
            // A server whose sign-in was lost is not called any more.
            let signed_in = spec.oauth.is_none()
                || matches!(self.oauth_state(spec), crate::OAuthState::Connected { .. });
            if signed_in && state.spec.as_ref() == Some(spec) && !conn.peer.is_transport_closed() {
                conn.in_flight.fetch_add(1, Ordering::SeqCst);
                return Ok(InFlight(conn.clone()));
            }
            // Changed configuration, or a server that died.
            if let Some(old) = state.conn.take() {
                old.close().await;
            }
        }
        if let Some((when, error)) = &state.failed
            && state.spec.as_ref() == Some(spec)
            && when.elapsed() < self.inner.options.retry_after
        {
            return Err(error.clone());
        }
        state.spec = Some(spec.clone());
        match self.start(spec, dir).await {
            Ok(conn) => {
                state.failed = None;
                conn.in_flight.fetch_add(1, Ordering::SeqCst);
                state.conn = Some(conn.clone());
                // Released before telling: whoever asks the state must not find it locked.
                drop(state);
                self.spawn_reaper();
                self.changed(&spec.name);
                Ok(InFlight(conn))
            }
            Err(error) => {
                let error_text = format!("MCP server {} unavailable: {error}", spec.name);
                // Not signed in: nothing was tried, and the sign-in may come at any time.
                if !crate::oauth::is_sign_in_message(&error) {
                    state.failed = Some((Instant::now(), error_text.clone()));
                    drop(state);
                    self.changed(&spec.name);
                }
                Err(error_text)
            }
        }
    }

    async fn start_http(&self, spec: &ServerSpec, url: &str) -> Result<Arc<Conn>, String> {
        crate::check_url(url)?;
        let mut config = StreamableHttpClientTransportConfig::with_uri(url);
        if let Some(name) = &spec.bearer_env {
            match (self.inner.secrets)(name).filter(|v| !v.trim().is_empty()) {
                Some(token) => config = config.auth_header(token.trim()),
                None => {
                    return Err(format!(
                        "the variable {name} (bearer_env) is empty or not set"
                    ));
                }
            }
        }
        let started = if let Some(oauth) = &spec.oauth {
            let dir = self
                .inner
                .oauth_dir
                .as_deref()
                .ok_or("OAuth has no folder for its tokens")?;
            let timeout = self.inner.options.start_timeout;
            let client = tokio::time::timeout(
                timeout,
                crate::oauth::client(dir, spec, oauth, self.inner.secrets.as_ref()),
            )
            .await
            .map_err(|_| format!("no answer after {} s", timeout.as_secs()))??;
            let transport = StreamableHttpClientTransport::with_client(client, config);
            tokio::time::timeout(timeout, Handler.serve(transport)).await
        } else {
            let transport = StreamableHttpClientTransport::from_config(config);
            tokio::time::timeout(self.inner.options.start_timeout, Handler.serve(transport)).await
        };
        let service = match started {
            Err(_) => {
                return Err(format!(
                    "no answer after {} s",
                    self.inner.options.start_timeout.as_secs()
                ));
            }
            Ok(Err(e)) => {
                if spec.oauth.is_some()
                    && crate::is_refusal(&e)
                    && let (Some(dir), Some(url)) = (&self.inner.oauth_dir, &spec.url)
                {
                    crate::oauth::FileStore::new(dir, &spec.name, url).mark_reconnect();
                }
                return Err(crate::http_error(spec, &e));
            }
            Ok(Ok(service)) => service,
        };
        Ok(Arc::new(Conn {
            peer: service.peer().clone(),
            service: AsyncMutex::new(service),
            last_used: Mutex::new(Instant::now()),
            in_flight: AtomicUsize::new(0),
            pid: None,
        }))
    }

    async fn start(&self, spec: &ServerSpec, dir: &Path) -> Result<Arc<Conn>, String> {
        if let Some(url) = &spec.url {
            return self.start_http(spec, url).await;
        }
        let mut command = Command::new(&spec.command);
        command
            .args(&spec.args)
            .env_clear()
            .current_dir(dir)
            .kill_on_drop(true);
        for name in &spec.env_from {
            if let Some(value) = (self.inner.secrets)(name) {
                command.env(name, value);
            }
        }
        command.envs(&spec.env);
        // The child leads its own process group: what it started stops with it.
        let (transport, stderr) = TokioChildProcess::builder(command)
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("cannot run `{}`: {e}", spec.command))?;
        let pid = transport.id();
        let tail = Arc::new(Mutex::new(String::new()));
        let mut reader = None;
        if let Some(mut stderr) = stderr {
            let tail = tail.clone();
            reader = Some(tokio::spawn(async move {
                let mut buf = [0u8; 1024];
                while let Ok(n) = stderr.read(&mut buf).await {
                    if n == 0 {
                        break;
                    }
                    let mut tail = tail.lock().unwrap();
                    tail.push_str(&String::from_utf8_lossy(&buf[..n]));
                    if tail.len() > STDERR_KEPT {
                        let cut = tail.ceil_char_boundary(tail.len() - STDERR_KEPT);
                        tail.drain(..cut);
                    }
                }
            }));
        }
        let started =
            tokio::time::timeout(self.inner.options.start_timeout, Handler.serve(transport)).await;
        // A server that fails leaves its last words on stderr: let them arrive.
        let explain = |what: String| {
            let tail = tail.lock().unwrap();
            let tail = tail.trim();
            if tail.is_empty() {
                what
            } else {
                format!("{what} ({tail})")
            }
        };
        let service = match started {
            Err(_) => {
                return Err(explain(format!(
                    "no answer after {} s",
                    self.inner.options.start_timeout.as_secs()
                )));
            }
            Ok(Err(e)) => {
                if let Some(reader) = reader {
                    let _ = tokio::time::timeout(Duration::from_millis(500), reader).await;
                }
                return Err(explain(e.to_string()));
            }
            Ok(Ok(service)) => service,
        };
        Ok(Arc::new(Conn {
            peer: service.peer().clone(),
            service: AsyncMutex::new(service),
            last_used: Mutex::new(Instant::now()),
            in_flight: AtomicUsize::new(0),
            pid,
        }))
    }

    /// Where an OAuth server stands according to its token file.
    pub fn oauth_state(&self, spec: &ServerSpec) -> crate::OAuthState {
        match &self.inner.oauth_dir {
            Some(dir) => crate::oauth::state_of(dir, spec),
            None => crate::OAuthState::NotConnected,
        }
    }

    /// Starts a sign-in to `spec`: the address to send the human to, and what
    /// to finish with. `redirect_uri` is where the provider sends them back.
    pub async fn authorize(
        &self,
        spec: &ServerSpec,
        redirect_uri: &str,
    ) -> Result<crate::Pending, String> {
        let oauth = spec
            .oauth
            .as_ref()
            .ok_or("this server does not use OAuth")?;
        let dir = self
            .inner
            .oauth_dir
            .as_deref()
            .ok_or("OAuth has no folder for its tokens")?;
        // What was running keeps the old tokens: it restarts after the sign-in.
        crate::oauth::authorize(dir, spec, oauth, redirect_uri, self.inner.secrets.as_ref()).await
    }

    /// Signs out of `spec`: the client is closed, the tokens are revoked at the
    /// provider when it can (best effort) and the file is deleted anyway.
    pub async fn logout(&self, spec: &ServerSpec) -> crate::Revocation {
        self.stop(&spec.name).await;
        match &self.inner.oauth_dir {
            Some(dir) => crate::oauth::forget(dir, spec).await,
            None => crate::Revocation::Unsupported,
        }
    }

    /// The server refused the sign-in for good: forget the tokens, close the
    /// client, and show "to reconnect" until the human signs in again.
    pub(crate) async fn lost_sign_in(&self, spec: &ServerSpec) {
        if let (Some(dir), Some(url)) = (&self.inner.oauth_dir, &spec.url) {
            crate::oauth::FileStore::new(dir, &spec.name, url).mark_reconnect();
        }
        self.stop(&spec.name).await;
    }

    /// Stops the servers named `name` (every folder), as when their
    /// configuration changes.
    pub async fn stop(&self, name: &str) {
        self.close_where(|key| key.0 == name).await;
        self.inner.listed.lock().unwrap().remove(name);
        self.changed(name);
    }

    /// Calls `observer` with the name of a server each time it starts, fails
    /// to start, is listed anew, or stops.
    pub fn on_change(&self, observer: impl Fn(&str) + Send + Sync + 'static) {
        *self.inner.observer.lock().unwrap() = Some(Arc::new(observer));
    }

    fn changed(&self, name: &str) {
        let observer = self.inner.observer.lock().unwrap().clone();
        if let Some(observer) = observer {
            observer(name);
        }
    }

    /// Where the server `name` stands (every folder together).
    pub async fn status(&self, name: &str) -> Status {
        let mut failed = None;
        let mut starting = false;
        for (key, slot) in self.slots() {
            if key.0 != name {
                continue;
            }
            // A start holds the lock: that is what "starting" is.
            let Ok(state) = slot.state.try_lock() else {
                starting = true;
                continue;
            };
            if state.conn.is_some() {
                let (tools, tokens) = self
                    .inner
                    .listed
                    .lock()
                    .unwrap()
                    .get(name)
                    .copied()
                    .unwrap_or_default();
                return Status::Ready { tools, tokens };
            }
            if let Some((_, error)) = &state.failed {
                failed = Some(error.clone());
            }
        }
        match (starting, failed) {
            (true, _) => Status::Starting,
            (false, Some(error)) => Status::Failed(error),
            (false, None) => Status::Idle,
        }
    }

    /// Stops every server, for the end of Veloce. Returns once they are gone.
    pub async fn shutdown(&self) {
        self.close_where(|_| true).await;
    }

    /// The servers running, as `(name, folder)`.
    pub async fn running(&self) -> Vec<(String, PathBuf)> {
        let mut running = Vec::new();
        for (key, slot) in self.slots() {
            if slot.state.lock().await.conn.is_some() {
                running.push(key);
            }
        }
        running.sort();
        running
    }

    /// Process ids of the servers, for the tests.
    #[doc(hidden)]
    pub async fn pids(&self) -> Vec<u32> {
        let mut pids = Vec::new();
        for (_, slot) in self.slots() {
            if let Some(conn) = &slot.state.lock().await.conn {
                pids.extend(conn.pid);
            }
        }
        pids
    }

    fn slots(&self) -> Vec<(Key, Arc<Slot>)> {
        let slots = self.inner.slots.lock().unwrap();
        slots.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
    }

    async fn close_where(&self, wanted: impl Fn(&Key) -> bool) {
        let closing =
            self.slots()
                .into_iter()
                .filter(|(key, _)| wanted(key))
                .map(|(_, slot)| async move {
                    let mut state = slot.state.lock().await;
                    state.spec = None;
                    state.failed = None;
                    if let Some(conn) = state.conn.take() {
                        conn.close().await;
                    }
                });
        futures::future::join_all(closing).await;
    }

    /// Stops what nobody called for a while, and what died.
    async fn reap(&self) {
        for (key, slot) in self.slots() {
            let Ok(mut state) = slot.state.try_lock() else {
                continue; // being started or called just now
            };
            let Some(conn) = &state.conn else { continue };
            let dead = conn.peer.is_transport_closed();
            let idle = conn.in_flight.load(Ordering::SeqCst) == 0
                && conn.last_used.lock().unwrap().elapsed() >= self.inner.options.idle;
            if (dead || idle)
                && let Some(conn) = state.conn.take()
            {
                conn.close().await;
                self.changed(&key.0);
            }
        }
    }

    fn spawn_reaper(&self) {
        if self.inner.reaper.swap(true, Ordering::SeqCst) {
            return;
        }
        let tick =
            (self.inner.options.idle / 4).clamp(Duration::from_millis(50), Duration::from_secs(30));
        let weak = Arc::downgrade(&self.inner);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(tick).await;
                let Some(inner) = weak.upgrade() else { break };
                Manager { inner }.reap().await;
            }
        });
    }
}
