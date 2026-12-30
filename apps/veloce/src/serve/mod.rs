//! `veloce serve`: the web interface and JSON-RPC 2.0, over WebSocket or over
//! stdin/stdout. Protocol: `docs/PROTOCOL.md`.
//!
//! This server can run commands: it only listens locally by default, and each
//! connection must come from a paired device or present the token.
//!
//! One module per domain: `rpc` routes each method to `conv`, `bots`,
//! `devices` or `system`; `http` is the network transport.

mod bot_merge;
mod bots;
mod complete;
mod connections;
mod conv;
mod cron;
pub mod devices;
mod http;
mod mcp;
mod mcp_servers;
#[cfg(test)]
mod mcp_servers_tests;
mod processes;
mod provider_check;
mod push;
mod quotas;
mod rpc;
mod signin;
mod system;
mod updates;
mod voice;

use std::io::{BufRead, Write};
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result};
use tokio::sync::{broadcast, mpsc};
use veloce_core::hub::Hub;
use veloce_proto::{Device, UpdateStatus};

use rpc::Client;
use updates::{Installed, System, Updates};

pub const MAX_REQUEST: usize = 1_000_000;
const ENGINES_STOP: std::time::Duration = std::time::Duration::from_secs(3);

/// Something every connection must hear about.
#[derive(Debug, Clone)]
pub enum Notice {
    DevicePaired(Device),
    DeviceRevoked(i64),
    /// Their numbers will be given again: nothing may be kept under them.
    ConversationsDeleted(Vec<i64>),
    /// Where the update stands, at each change.
    Update(UpdateStatus),
    /// The list of the kept processes, at each change.
    Processes(serde_json::Value),
    /// Is a window showing this conversation? It answers `push.seen`.
    Presence {
        conversation: i64,
        ask: u64,
    },
    /// A conversation that turned unread or was read, as it is now.
    Conversation(Box<veloce_proto::Conversation>),
    /// Where the sign-in of an MCP server stands, after each change.
    McpState(serde_json::Value),
    /// A line of an installation, or its end (`providers.install`).
    Install(veloce_proto::InstallProgress),
    /// The last global subscription quotas, after a reading.
    Quotas(Vec<veloce_proto::QuotaStatus>),
    /// The engines of the voice, at each change.
    Voice(Box<veloce_proto::VoiceStatus>),
    /// A call began, under this name: the others end.
    Call(String),
}

/// State shared by all the connections.
pub struct Server {
    pub hub: Arc<Hub>,
    /// Token of the command line and of scripts.
    pub token: String,
    /// `[web] public_url` of the global config.
    pub public_url: Option<String>,
    /// Where the server listens; `None` over stdin/stdout.
    pub address: Option<SocketAddr>,
    pub notices: broadcast::Sender<Notice>,
    pub updates: Arc<Updates>,
    pub push: Arc<push::Push>,
    /// The OAuth sign-ins under way (`mcp.oauth.*`).
    pub oauth: mcp::StateStore,
    /// What `providers.install` runs, and the one installation at a time.
    pub installs: crate::install::Installs,
    /// The sign-in to a subscription under way (`signin.*`).
    pub signins: signin::SignIns,
    /// What was last read of the Vibe subscriptions (`providers.status`).
    pub allowances: Arc<crate::providers::Allowances>,
    /// Coalesces OpenCode Go readings at requests and turn ends.
    pub quotas: Arc<quotas::Refresh>,
    /// What listens and speaks during a call (`voice.*`).
    pub voice: voice::Voice,
}

impl Server {
    /// Without `system`, updates are never looked for.
    fn new(
        hub: Arc<Hub>,
        token: String,
        address: Option<SocketAddr>,
        system: Option<Arc<dyn System>>,
    ) -> Result<Arc<Self>> {
        let public_url = hub.team().config()?.web.public_url;
        let notices = broadcast::channel(16).0;
        let updates = Updates::new(system, notices.clone());
        let team = hub.team();
        let push = push::Push::new(
            team.global.clone(),
            team.store.clone(),
            public_url.clone(),
            notices.clone(),
            Arc::new(push::Internet::new()?),
        );
        Ok(Arc::new(Self {
            oauth: mcp::StateStore::default(),
            installs: Default::default(),
            signins: Default::default(),
            allowances: Default::default(),
            quotas: Default::default(),
            voice: voice::Voice::new()?,
            push,
            hub,
            token,
            public_url,
            address,
            notices,
            updates,
        }))
    }
}

/// Access token, created on first launch and readable by the user only.
pub fn token(global: &Path) -> Result<String> {
    let path = global.join("serve.token");
    if let Ok(token) = std::fs::read_to_string(&path) {
        let token = token.trim().to_owned();
        anyhow::ensure!(token.len() >= 32, "{} is too short", path.display());
        return Ok(token);
    }
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).context("random generator unavailable")?;
    let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    std::fs::create_dir_all(global)?;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(&path)?.write_all(token.as_bytes())?;
    Ok(token)
}

pub async fn listen(hub: Arc<Hub>, address: SocketAddr, token: String) -> Result<()> {
    let system = Arc::new(Installed::new(hub.clone(), address));
    let server = Server::new(hub, token, Some(address), Some(system))?;
    server.updates.start();
    processes::watch(&server.hub, server.notices.clone());
    conv::watch(&server.hub, server.notices.clone());
    quotas::watch(&server);
    cron::watch(&server.hub);
    mcp::watch(&server);
    server.push.clone().watch(server.hub.notices());
    let served = server.clone();
    // Kept processes are in groups of their own: no signal reaches them.
    let stopped = stop_signal()?;
    let result = tokio::select! {
        result = http::listen(server, address) => result,
        () = stopped => Ok(()),
    };
    close(&served).await;
    result
}

/// Ends the kept processes and the engines of the voice, within a few seconds: systemd waits, and so does
/// the restart of an update.
async fn close(server: &Server) {
    let processes = async {
        if let Some(processes) = server.hub.processes() {
            processes.shutdown().await;
        }
    };
    // One that is starting is waited for: not longer than this. It dies with
    // the server anyway.
    let engines = tokio::time::timeout(ENGINES_STOP, server.voice.shutdown());
    let _ = tokio::join!(processes, engines);
}

/// Over once the server is asked to end. Listening starts at once.
#[cfg(unix)]
fn stop_signal() -> Result<impl Future<Output = ()>> {
    use tokio::signal::unix::{SignalKind, signal};
    let mut term = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    Ok(async move {
        tokio::select! {
            _ = term.recv() => {}
            _ = interrupt.recv() => {}
        }
    })
}

#[cfg(not(unix))]
fn stop_signal() -> Result<impl Future<Output = ()>> {
    Ok(async {
        let _ = tokio::signal::ctrl_c().await;
    })
}

/// For an application that runs Veloce as a subprocess: one line per message,
/// without a token, the parent already having all the user's rights.
pub async fn stdio(hub: Arc<Hub>) -> Result<()> {
    let server = Server::new(hub, String::new(), None, None)?;
    quotas::watch(&server);
    let served = server.clone();
    let stopped = stop_signal()?;
    let mut stopped = std::pin::pin!(stopped);
    let (input, mut requests) = mpsc::channel::<std::io::Result<String>>(16);
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            if input.blocking_send(line).is_err() {
                break;
            }
        }
    });
    let (out, mut lines) = mpsc::channel::<String>(256);
    let writer = std::thread::spawn(move || {
        while let Some(line) = lines.blocking_recv() {
            if writeln!(std::io::stdout(), "{line}").is_err() {
                break;
            }
        }
    });
    let mut client = Client::new(server, out, None);
    loop {
        let line = tokio::select! {
            line = requests.recv() => line,
            () = &mut stopped => None,
        };
        let Some(line) = line else {
            break;
        };
        if !client.handle(&line?).await {
            break;
        }
    }
    close(&served).await;
    drop(client);
    let _ = tokio::task::spawn_blocking(move || writer.join()).await;
    Ok(())
}
