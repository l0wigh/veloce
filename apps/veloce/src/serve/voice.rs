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
use crate::voice::files::VoiceFiles;
use crate::voice::output::{Speaker, Speech};
use crate::voice::tongue::{self, Tongue};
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
    /// What does the installations, to give one up.
    downloads: Mutex<HashMap<VoicePackage, tokio::task::JoinHandle<()>>>,
    /// Held while the settings are written.
    saving: Mutex<()>,
    /// The voice files for Pocket TTS, served once another voice is asked.
    files: tokio::sync::Mutex<Option<VoiceFiles>>,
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
            downloads: Mutex::default(),
            saving: Mutex::default(),
            files: tokio::sync::Mutex::default(),
        })
    }

    /// Stops the engines, then what served their voices.
    pub async fn shutdown(&self) {
        self.engines.shutdown().await;
        self.files.lock().await.take();
    }

    pub(super) fn installs(&self) -> MutexGuard<'_, HashMap<VoicePackage, VoiceInstall>> {
        self.installs.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn downloads(
        &self,
    ) -> MutexGuard<'_, HashMap<VoicePackage, tokio::task::JoinHandle<()>>> {
        self.downloads
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Gives up an installation under way.
    async fn cancel(&self, id: VoicePackage) {
        let download = self.downloads().remove(&id);
        if let Some(download) = download {
            download.abort();
            // Its end lets go of the folder.
            let _ = download.await;
            self.installs().remove(&id);
        }
    }

    pub(super) fn installing(&self, id: VoicePackage) -> bool {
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
    let language = spoken(&voice.input, None);
    let listens = catalog::listener(voice.input.package, &language, |id| ready(server, id));
    Ok(VoiceStatus {
        listens,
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
            server.voice.cancel(id).await;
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
        if voice
            .input
            .package
            .is_some_and(|id| !catalog::LISTENERS.contains(&id))
        {
            bail!("`package` does not listen");
        }
    }
    if let Some(side) = output {
        voice.output = checked(side)?;
        voice.output.package = None;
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
    let mut downloads = server.voice.downloads();
    {
        let mut installs = server.voice.installs();
        if matches!(installs.get(&id), Some(VoiceInstall::Installing { .. })) {
            return Ok(());
        }
        installs.insert(id, VoiceInstall::Installing { received: 0 });
    }
    let server = server.clone();
    let download = tokio::spawn(async move {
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
    downloads.insert(id, download);
    Ok(())
}

/// Starts the local engines chosen, for the first sentence not to wait. A
/// failure is told when the engine is needed.
fn warm(server: &Arc<Server>) -> Result<()> {
    let voice = config(server)?;
    let speaks =
        if !ready(server, VoicePackage::Pocket) && ready(server, VoicePackage::PocketEnglish) {
            VoicePackage::PocketEnglish
        } else {
            VoicePackage::Pocket
        };
    if voice.output.engine == VoiceEngine::Local {
        let server = server.clone();
        tokio::spawn(async move { local(&server, speaks).await.map(drop) });
    }
    if voice.input.engine == VoiceEngine::Local {
        let server = server.clone();
        tokio::spawn(async move {
            let language = spoken(&voice.input, None);
            let id = listener(&server, &voice.input, &language);
            let lease = local(&server, id).await?;
            if id == VoicePackage::TinyAsr {
                // It reads the model of a language when it is first asked.
                let url = format!("{}/load?language={language}", lease.url);
                let _ = server.voice.http.post(url).send().await;
            }
            Ok::<_, Refused>(())
        });
    }
    Ok(())
}

/// The language that is spoken: that of the settings, that of the interface,
/// that of Veloce.
fn spoken(side: &VoiceSide, interface: Option<String>) -> String {
    code(side.language.clone().or(interface)).unwrap_or_else(|| veloce_i18n::language().to_owned())
}

/// A language as the engines take it: `fr`.
fn code(language: Option<String>) -> Option<String> {
    language.filter(|l| (2..=3).contains(&l.len()) && l.bytes().all(|b| b.is_ascii_lowercase()))
}

/// The local engine that listens. If none can, the one whose absence is told.
fn listener(server: &Server, side: &VoiceSide, language: &str) -> VoicePackage {
    let ready = |id| ready(server, id);
    catalog::listener(side.package, language, ready)
        .or(side.package)
        .unwrap_or(catalog::LISTENERS[0])
}

/// Whether a local engine may be run now.
fn ready(server: &Server, id: VoicePackage) -> bool {
    !server.voice.installing(id) && install::installed(&root(server), &catalog::package(id))
}

/// A local engine, running.
async fn local(server: &Server, id: VoicePackage) -> Result<Lease, Refused> {
    let root = root(server);
    if !ready(server, id) {
        let name = catalog::name(id);
        return Err(Refused::Unusable(t!("voice.not_installed", name = name)));
    }
    let launch = catalog::launch(id, &install::folder(&root, id))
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
            let spoken = spoken(&side, language.clone());
            let id = listener(server, &side, &spoken);
            let lease = local(server, id).await?;
            if id == VoicePackage::TinyAsr {
                return input::transcribe_tinyasr(&server.voice.http, &lease.url, wav, &spoken)
                    .await
                    .map_err(|e| Refused::Broken(format!("{e:#}")));
            }
            let to = Remote {
                url: format!("{}/v1", lease.url),
                key: None,
                model: None,
            };
            (to, Some(lease))
        }
    };
    let language = code(side.language.or(language));
    let is_local = side.engine == VoiceEngine::Local;
    input::transcribe(&server.voice.http, &to, wav, language.as_deref(), is_local)
        .await
        .map_err(|e| Refused::Broken(format!("{e:#}")))
}

/// Who a text is said for.
#[derive(Debug, Default)]
pub struct Said<'a> {
    /// The bot of the call.
    pub bot: Option<&'a str>,
    /// A voice to try, of the catalog: it wins over that of the bot.
    pub voice: Option<&'static str>,
}

/// The voice of the local engine: the one tried, that of the bot, the general
/// one. An unknown name, in a file written by hand, is passed over.
fn chosen_voice(server: &Server, said: &Said, general: Option<&str>) -> &'static str {
    let bot = said.bot.and_then(|name| {
        let config = server.hub.team().config().ok()?;
        catalog::voice(config.bots.get(name)?.voice.as_deref()?)
    });
    said.voice
        .or(bot)
        .or_else(|| general.and_then(catalog::voice))
        .unwrap_or_else(catalog::default_voice)
}

/// The address the engine of `id` gets `voice` from; none for its own.
async fn voice_url(
    server: &Server,
    id: VoicePackage,
    voice: &str,
) -> Result<Option<String>, Refused> {
    if voice == catalog::default_voice() {
        return Ok(None);
    }
    let mut held = server.voice.files.lock().await;
    let files = match held.take() {
        Some(files) => files,
        None => VoiceFiles::start(root(server))
            .await
            .map_err(|e| Refused::Broken(t!("voice.start_failed", error = e)))?,
    };
    Ok(Some(held.insert(files).url_of(id, voice)))
}

/// What says each part of a text with the local engines, and what holds them.
/// With one language installed, it says it all.
async fn local_parts(
    server: &Server,
    text: &str,
    voice: &str,
) -> Result<(Vec<(Speaker, String)>, Vec<Lease>), Refused> {
    let french = ready(server, VoicePackage::Pocket);
    let texts = match (french, ready(server, VoicePackage::PocketEnglish)) {
        (true, true) => tongue::split(text),
        (true, false) => vec![(Tongue::French, text.to_owned())],
        (false, true) => vec![(Tongue::English, text.to_owned())],
        (false, false) => {
            let name = "Pocket TTS";
            return Err(Refused::Unusable(t!("voice.not_installed", name = name)));
        }
    };
    let mut leases = Vec::new();
    let mut parts = Vec::new();
    for (tongue, text) in texts {
        let id = match tongue {
            Tongue::French => VoicePackage::Pocket,
            Tongue::English => VoicePackage::PocketEnglish,
        };
        let lease = local(server, id).await?;
        let by = Speaker::Pocket {
            url: lease.url.clone(),
            voice_url: voice_url(server, id, voice).await?,
        };
        leases.push(lease);
        parts.push((by, text));
    }
    Ok((parts, leases))
}

/// The sound of a text. The engines are held until the sound is dropped.
pub async fn say(server: &Server, text: &str, said: Said<'_>) -> Result<Speech, Refused> {
    if text.chars().count() > MAX_TEXT {
        return Err(Refused::TooLong(t!("voice.too_long")));
    }
    let side = config(server)
        .map_err(|e| Refused::Unusable(format!("{e:#}")))?
        .output;
    let (parts, leases) = match side.engine {
        VoiceEngine::Browser => return Err(Refused::Unusable(t!("voice.in_browser"))),
        VoiceEngine::Openai => {
            // Another server has its own voices: not those of the bots.
            let to = remote(&side)?;
            let voice = side.voice;
            let by = Speaker::Openai { to, voice };
            (vec![(by, text.to_owned())], Vec::new())
        }
        VoiceEngine::Local => {
            let voice = chosen_voice(server, &said, side.voice.as_deref());
            local_parts(server, text, voice).await?
        }
    };
    let Speech { rate, pcm } = output::speak_all(&server.voice.http, parts)
        .await
        .map_err(|e| Refused::Broken(format!("{e:#}")))?;
    let pcm = pcm
        .map(move |chunk| {
            let _held = &leases;
            chunk
        })
        .boxed();
    Ok(Speech { rate, pcm })
}
