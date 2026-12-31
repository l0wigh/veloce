//! TinyASR: the local engine that Veloce runs from its own binary, as
//! `veloce tinyasr`. A process apart, as the other engines: its memory goes
//! with it, and its failure is not that of the server.
//!
//! `POST /transcribe?language=fr`, a WAV (16 kHz, mono, 16 bits), gives
//! `{"text": …}`; `POST /load?language=fr` gets ready for that language.

use std::collections::HashMap;
use std::convert::Infallible;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::{Context as _, Result, anyhow, ensure};
use http_body_util::{BodyExt as _, Full, Limited};
use hyper::body::{Bytes, Incoming};
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use tinyasr::{DEFAULT_BEAM, Models, Transcription};
use tokio::net::TcpListener;

/// The models: each has several languages, and hears one at a time.
const MODELS: [(&str, &[&str]); 2] = [
    ("fr-de.tzf", &["fr", "de"]),
    ("en-es-it-pt.tzf", &["en", "es", "it", "pt"]),
];
/// What tells speech from noise.
const VAD: &str = "silero_vad.onnx";
/// More threads than that gain nothing on a sentence.
const THREADS: usize = 4;
/// Bytes of a WAV, over what the server takes from a client.
const MAX_WAV: usize = 8_000_000;

/// Whether TinyASR, as Veloce installs it, hears this language.
pub fn hears(language: &str) -> bool {
    model_of(language).is_some()
}

fn model_of(language: &str) -> Option<&'static str> {
    let of = MODELS.iter().find(|(_, all)| all.contains(&language));
    of.map(|(file, _)| *file)
}

struct Ears {
    dir: PathBuf,
    /// Those used once, by file. Held during the work: one speech at a time.
    loaded: Mutex<HashMap<&'static str, Models>>,
}

impl Ears {
    /// Runs `work` with the model of a language, read the first time.
    fn with<T>(&self, language: &str, work: impl FnOnce(&Models) -> Result<T>) -> Result<T> {
        let file = model_of(language)
            .ok_or_else(|| anyhow!("TinyASR does not have the language `{language}`"))?;
        let mut loaded = self.loaded.lock().unwrap_or_else(PoisonError::into_inner);
        if !loaded.contains_key(file) {
            let mut models = Models::load_file(self.dir.join(file), self.dir.join(VAD))
                .map_err(|e| anyhow!("{file}: {e}"))?;
            let threads = std::thread::available_parallelism().map_or(1, usize::from);
            models.set_threads(threads.min(THREADS));
            loaded.insert(file, models);
        }
        work(&loaded[file])
    }

    fn transcribe(&self, language: &str, wav: &[u8]) -> Result<String> {
        let sound = samples(wav)?;
        self.with(language, |models| {
            let mut heard =
                Transcription::new(models, language, DEFAULT_BEAM).map_err(anyhow::Error::msg)?;
            heard.push(&sound);
            heard.finish();
            let mut text = String::new();
            for word in heard.flatten() {
                if !word.join && !text.is_empty() {
                    text.push(' ');
                }
                text.push_str(&word.text);
            }
            Ok(text)
        })
    }
}

/// The samples of a WAV of 16 kHz, mono, 16 bits.
fn samples(wav: &[u8]) -> Result<Vec<f32>> {
    let bad = || anyhow!("not a WAV of 16 kHz, mono, 16 bits");
    ensure!(
        wav.get(..4) == Some(b"RIFF") && wav.get(8..12) == Some(b"WAVE"),
        bad()
    );
    let mut rest = &wav[12..];
    let mut format = false;
    while let Some((head, after)) = rest.split_at_checked(8) {
        let size = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
        // A recording may end before what it announces.
        let chunk = &after[..size.min(after.len())];
        match &head[..4] {
            b"fmt " => {
                // PCM, one channel, 16 kHz; then the bits of a sample.
                let expected = [1, 0, 1, 0, 0x80, 0x3e, 0, 0];
                format = chunk.starts_with(&expected) && chunk.get(14..16) == Some(&[16, 0]);
            }
            b"data" => {
                ensure!(format, bad());
                let (pairs, _) = chunk.as_chunks::<2>();
                let sample = |pair: &[u8; 2]| f32::from(i16::from_le_bytes(*pair)) / 32768.0;
                return Ok(pairs.iter().map(sample).collect());
            }
            _ => {}
        }
        // Chunks begin on an even byte.
        rest = after.get(size + size % 2..).unwrap_or_default();
    }
    Err(bad())
}

/// `veloce tinyasr`: serves the models of `dir` on the loopback, until killed.
pub fn run(dir: &Path, port: u16) -> Result<()> {
    let ears = Arc::new(Ears {
        dir: dir.to_owned(),
        loaded: Mutex::default(),
    });
    crate::block_on(async move {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))
            .await
            .with_context(|| format!("port {port}"))?;
        serve(listener, ears).await
    })
}

async fn serve(listener: TcpListener, ears: Arc<Ears>) -> Result<()> {
    loop {
        let Ok((stream, _)) = listener.accept().await else {
            // Out of descriptors: not to spin on it.
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            continue;
        };
        let ears = ears.clone();
        tokio::spawn(async move {
            let service = service_fn(move |request| answer(ears.clone(), request));
            // A server that goes away is nothing to report.
            let _ = hyper::server::conn::http1::Builder::new()
                .serve_connection(TokioIo::new(stream), service)
                .await;
        });
    }
}

async fn answer(
    ears: Arc<Ears>,
    request: Request<Incoming>,
) -> Result<Response<Full<Bytes>>, Infallible> {
    let (status, body) = match asked(ears, request).await {
        Ok(Some(text)) => (StatusCode::OK, serde_json::json!({ "text": text })),
        Ok(None) => (StatusCode::NOT_FOUND, serde_json::json!({})),
        Err(e) => {
            let error = format!("{e:#}");
            (
                StatusCode::BAD_REQUEST,
                serde_json::json!({ "error": error }),
            )
        }
    };
    let mut response = Response::new(Full::new(body.to_string().into()));
    *response.status_mut() = status;
    Ok(response)
}

/// `None`: there is nothing at this address.
async fn asked(ears: Arc<Ears>, request: Request<Incoming>) -> Result<Option<String>> {
    let listens = match request.uri().path() {
        "/transcribe" => true,
        "/load" => false,
        _ => return Ok(None),
    };
    if request.method() != Method::POST {
        return Ok(None);
    }
    let query = request.uri().query().unwrap_or_default();
    let language = query.strip_prefix("language=").unwrap_or_default();
    let language = language.to_owned();
    let body = Limited::new(request.into_body(), MAX_WAV).collect().await;
    let wav = body.map_err(|e| anyhow!("{e}"))?.to_bytes();
    let work = move || {
        if listens {
            ears.transcribe(&language, &wav)
        } else {
            ears.with(&language, |_| Ok(String::new()))
        }
    };
    tokio::task::spawn_blocking(work).await?.map(Some)
}

#[cfg(test)]
#[path = "tinyasr_tests.rs"]
mod tests;
