//! `voice.*`: which engines listen and speak, their installation, and what the
//! routes `/api/voice/*` ask of them.
//!
//! Like `providers.install`, open to any authenticated client. It gives the
//! name of a package, never where it comes from (`voice/catalog.rs`). The sound
//! is never written to the disk nor to a log.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow, bail};
use futures::StreamExt as _;
use serde_json::Value;
use veloce_core::config::VoiceConfig;
use veloce_i18n::t;
use veloce_proto::{
    VoiceEngine, VoiceInstall, VoicePackage, VoicePackageStatus, VoiceSide, VoiceStatus,
};

use super::rpc::{Client, Outcome, Params, reply, unknown};
use super::{Notice, Server};
use crate::voice::engine::{Engines, IDLE, Lease};
use crate::voice::output::{Speaker, Speech};
use crate::voice::{Remote, catalog, input, install, output, settings};

/// Implemented methods of this module, announced by `server.hello`.
pub const METHODS: &[&str] = &[
    "voice.status",
    "voice.set",
    "voice.install",
    "voice.remove",
    "voice.warm",
];

/// Longest text said at once: the interface sends sentences.
const MAX_TEXT: usize = 2000;
/// Longest name of a call, drawn by the interface.
const MAX_CALL: usize = 64;
/// Longest value of a setting.
const MAX_VALUE: usize = 500;
const CONNECT: Duration = Duration::from_secs(5);
/// Between two notifications of a download.
const TELL_EVERY: Duration = Duration::from_millis(500);

/// The voice of a server.
pub struct Voice {
    pub engines: Arc<Engines>,
    http: reqwest::Client,
    /// Installations under way, and why the last ones failed.
    installs: Mutex<HashMap<VoicePackage, VoiceInstall>>,
    /// Held while the settings are written.
    saving: Mutex<()>,
}

impl Voice {
    pub fn new() -> Result<Self> {
        Ok(Self {
            engines: Engines::new(IDLE),
            // A redirection could take the voice of the human elsewhere.
            http: reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .connect_timeout(CONNECT)
                .build()?,
            installs: Mutex::default(),
            saving: Mutex::default(),
        })
    }

    fn installs(&self) -> MutexGuard<'_, HashMap<VoicePackage, VoiceInstall>> {
        self.installs.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn installing(&self, id: VoicePackage) -> bool {
        matches!(
            self.installs().get(&id),
            Some(VoiceInstall::Installing { .. })
        )
    }
}

/// Why a route of the voice gives nothing.
#[derive(Debug)]
pub enum Refused {
    /// The human has something to install or to set.
    Unusable(String),
    /// The engine failed.
    Broken(String),
    TooLong(String),
}

fn root(server: &Server) -> PathBuf {
    install::root(&server.hub.team().global)
}

fn config(server: &Server) -> Result<VoiceConfig> {
    Ok(server.hub.team().config()?.voice)
}

fn status(server: &Server) -> Result<VoiceStatus> {
    let voice = config(server)?;
    let (root, supported) = (root(server), catalog::supported());
    let installs = server.voice.installs().clone();
    let packages = catalog::ALL.map(|id| {
        let package = catalog::package(id);
        let state = match installs.get(&id) {
            Some(state @ VoiceInstall::Installing { .. }) => state.clone(),
            _ if !supported => VoiceInstall::Unsupported,
            _ if install::installed(&root, &package) => VoiceInstall::Installed,
            Some(state) => state.clone(),
            None => VoiceInstall::Absent,
        };
        VoicePackageStatus {
            package: id,
            name: catalog::name(id).to_owned(),
            size: package.size(),
            install: state,
        }
    });
    Ok(VoiceStatus {
        input: voice.input,
        output: voice.output,
        packages: packages.into(),
        voices: catalog::voices(),
    })
}

/// Tells every connection where the voice stands, and returns it.
fn tell(server: &Server) -> Result<VoiceStatus> {
    let status = status(server)?;
    // Nobody listening is not an error.
    let _ = server.notices.send(Notice::Voice(Box::new(status.clone())));
    Ok(status)
}

pub async fn call(client: &mut Client, method: &str, p: Params<'_>) -> Outcome {
    let server = &client.server;
    let package = || {
        p.parsed::<VoicePackage>("package")?
            .ok_or_else(|| anyhow!("`package` is required"))
    };
    match method {
        "voice.status" => reply(status(server)?),
        "voice.set" => {
            let (input, output) = (p.parsed("input")?, p.parsed("output")?);
            set(server, input, output)?;
            reply(tell(server)?)
        }
        "voice.install" => {
            begin_install(server, package()?)?;
            reply(tell(server)?)
        }
        "voice.remove" => {
            let id = package()?;
            if server.voice.installing(id) {
                return Err(anyhow!(t!("voice.busy")).into());
            }
            server.voice.engines.stop(id).await;
            let root = root(server);
            tokio::task::spawn_blocking(move || install::remove(&root, id)).await??;
            server.voice.installs().remove(&id);
            reply(tell(server)?)
        }
        "voice.warm" => {
            // One microphone at a time, whatever becomes of the engines.
            if let Some(call) = p.optional_text("call")? {
                if call.is_empty() || call.len() > MAX_CALL {
                    return Err(anyhow!("`call` is invalid").into());
                }
                let _ = server.notices.send(Notice::Call(call.to_owned()));
            }
            warm(server)?;
            reply(Value::Null)
        }
        _ => unknown(method),
    }
}

fn set(server: &Server, input: Option<VoiceSide>, output: Option<VoiceSide>) -> Result<()> {
    let _saving = server.voice.saving.lock();
    let mut voice = config(server)?;
    if let Some(side) = input {
        voice.input = checked(side)?;
    }
    if let Some(side) = output {
        voice.output = checked(side)?;
    }
    settings::save(&server.hub.team().global.join("config.toml"), &voice)
}

/// Without spaces around nor empty values, and with an address that may work.
fn checked(mut side: VoiceSide) -> Result<VoiceSide> {
    for value in [
        &mut side.language,
        &mut side.voice,
        &mut side.url,
        &mut side.api_key_env,
        &mut side.model,
    ] {
        *value = value
            .take()
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty());
        if let Some(value) = value
            && (value.len() > MAX_VALUE || value.contains(char::is_control))
        {
            bail!("a value is invalid");
        }
    }
    if side.engine == VoiceEngine::Openai {
        address(&side)?;
    }
    Ok(side)
}

fn address(side: &VoiceSide) -> Result<String> {
    let Some(url) = &side.url else {
        bail!(t!("voice.no_url"));
    };
    let valid = reqwest::Url::parse(url)
        .is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.has_host());
    if !valid {
        bail!(t!("voice.bad_url"));
    }
    Ok(url.trim_end_matches('/').to_owned())
}

fn begin_install(server: &Arc<Server>, id: VoicePackage) -> Result<()> {
    if !catalog::supported() {
        bail!(t!("voice.unsupported"));
    }
    {
        let mut installs = server.voice.installs();
        if matches!(installs.get(&id), Some(VoiceInstall::Installing { .. })) {
            return Ok(());
        }
        installs.insert(id, VoiceInstall::Installing { received: 0 });
    }
    let server = server.clone();
    tokio::spawn(async move {
        // The version it replaces, if any.
        server.voice.engines.stop(id).await;
        let mut told = Instant::now();
        let progress = |received| {
            server
                .voice
                .installs()
                .insert(id, VoiceInstall::Installing { received });
            if told.elapsed() >= TELL_EVERY {
                told = Instant::now();
                let _ = tell(&server);
            }
        };
        let done = install::install(&root(&server), &catalog::package(id), progress).await;
        match done {
            Ok(()) => server.voice.installs().remove(&id),
            Err(e) => {
                let message = format!("{e:#}");
                server
                    .voice
                    .installs()
                    .insert(id, VoiceInstall::Failed { message })
            }
        };
        let _ = tell(&server);
    });
    Ok(())
}

/// Starts the local engines chosen, for the first sentence not to wait. A
/// failure is told when the engine is needed.
fn warm(server: &Arc<Server>) -> Result<()> {
    let voice = config(server)?;
    for (id, side) in [
        (VoicePackage::Whisper, voice.input),
        (VoicePackage::Pocket, voice.output),
    ] {
        if side.engine == VoiceEngine::Local {
            let server = server.clone();
            tokio::spawn(async move { local(&server, id, &side).await.map(drop) });
        }
    }
    Ok(())
}

/// The local engine of a side, running.
async fn local(server: &Server, id: VoicePackage, side: &VoiceSide) -> Result<Lease, Refused> {
    let root = root(server);
    if server.voice.installing(id) || !install::installed(&root, &catalog::package(id)) {
        let name = catalog::name(id);
        return Err(Refused::Unusable(t!("voice.not_installed", name = name)));
    }
    let launch = catalog::launch(id, &install::folder(&root, id), side.voice.as_deref())
        .map_err(|e| Refused::Broken(t!("voice.start_failed", error = e)))?;
    server
        .voice
        .engines
        .get(id, launch)
        .await
        .map_err(|e| Refused::Broken(format!("{e:#}")))
}

/// The other server of a side.
fn remote(side: &VoiceSide) -> Result<Remote, Refused> {
    let url = address(side).map_err(|e| Refused::Unusable(e.to_string()))?;
    let key = match &side.api_key_env {
        None => None,
        Some(name) => match std::env::var(name) {
            Ok(key) if !key.is_empty() => Some(key),
            _ => return Err(Refused::Unusable(t!("voice.no_key", name = name))),
        },
    };
    Ok(Remote {
        url,
        key,
        model: side.model.clone(),
    })
}

/// Text of a WAV. `language`: that of the interface, if none was set.
pub async fn hear(
    server: &Server,
    wav: Vec<u8>,
    language: Option<String>,
) -> Result<String, Refused> {
    let side = config(server)
        .map_err(|e| Refused::Unusable(format!("{e:#}")))?
        .input;
    let (to, _lease) = match side.engine {
        VoiceEngine::Browser => return Err(Refused::Unusable(t!("voice.in_browser"))),
        VoiceEngine::Openai => (remote(&side)?, None),
        VoiceEngine::Local => {
            let lease = local(server, VoicePackage::Whisper, &side).await?;
            let to = Remote {
                url: format!("{}/v1", lease.url),
                key: None,
                model: None,
            };
            (to, Some(lease))
        }
    };
    let language = side
        .language
        .or(language)
        .filter(|l| (2..=3).contains(&l.len()) && l.bytes().all(|b| b.is_ascii_lowercase()));
    let is_local = side.engine == VoiceEngine::Local;
    input::transcribe(&server.voice.http, &to, wav, language.as_deref(), is_local)
        .await
        .map_err(|e| Refused::Broken(format!("{e:#}")))
}

/// The sound of a text. The engine is held until the sound is dropped.
pub async fn say(server: &Server, text: &str) -> Result<Speech, Refused> {
    if text.chars().count() > MAX_TEXT {
        return Err(Refused::TooLong(t!("voice.too_long")));
    }
    let side = config(server)
        .map_err(|e| Refused::Unusable(format!("{e:#}")))?
        .output;
    let (by, lease) = match side.engine {
        VoiceEngine::Browser => return Err(Refused::Unusable(t!("voice.in_browser"))),
        VoiceEngine::Openai => {
            let to = remote(&side)?;
            let voice = side.voice;
            (Speaker::Openai { to, voice }, None)
        }
        VoiceEngine::Local => {
            let lease = local(server, VoicePackage::Pocket, &side).await?;
            let url = lease.url.clone();
            (Speaker::Pocket { url }, Some(lease))
        }
    };
    let Speech { rate, pcm } = output::speak(&server.voice.http, &by, text)
        .await
        .map_err(|e| Refused::Broken(format!("{e:#}")))?;
    let pcm = pcm
        .map(move |chunk| {
            let _held = &lease;
            chunk
        })
        .boxed();
    Ok(Speech { rate, pcm })
}
