//! Speaking: a text as sound, played as it is made.

use std::time::Duration;

use anyhow::{Result, anyhow};
use futures::StreamExt;
use futures::stream::{self, BoxStream};
use hyper::body::Bytes;
use reqwest::header::CONTENT_TYPE;

use super::Remote;
use super::input::{refusal, unreachable_error};

/// Longest wait for the answer, then between two pieces of the sound. The
/// whole of it has no limit.
const SILENCE: Duration = Duration::from_secs(30);
/// Longest header of a WAV.
const HEADER: usize = 64 * 1024;

/// Who speaks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Speaker {
    /// Pocket TTS: `POST <url>/tts`, a form with `text`, and `voice_url` for
    /// another voice than the one it was started with.
    Pocket {
        url: String,
        voice_url: Option<String>,
    },
    /// `POST <url>/audio/speech` as OpenAI does, asked for WAV.
    Openai { to: Remote, voice: Option<String> },
}

/// The sound of a text: PCM, 16 bits little-endian, mono.
pub struct Speech {
    /// Samples per second.
    pub rate: u32,
    /// Always whole samples. Dropping it stops the engine.
    pub pcm: BoxStream<'static, Result<Bytes>>,
}

/// Returns once the header of the sound has arrived.
pub async fn speak(http: &reqwest::Client, by: &Speaker, text: &str) -> Result<Speech> {
    let (request, key) = match by {
        Speaker::Pocket { url, voice_url } => {
            let request = http
                .post(format!("{url}/tts"))
                .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(form(text, voice_url.as_deref())?);
            (request, None)
        }
        Speaker::Openai { to, voice } => {
            let mut body = serde_json::json!({ "input": text, "response_format": "wav" });
            if let Some(model) = &to.model {
                body["model"] = model.as_str().into();
            }
            if let Some(voice) = voice {
                body["voice"] = voice.as_str().into();
            }
            let mut request = http.post(format!("{}/audio/speech", to.url)).json(&body);
            if let Some(key) = &to.key {
                request = request.bearer_auth(key);
            }
            (request, to.key.as_deref())
        }
    };
    let answer = tokio::time::timeout(SILENCE, request.send())
        .await
        .map_err(|e| unreachable_error(&e))?
        .map_err(|e| unreachable_error(&anyhow::Error::from(e.without_url())))?;
    if !answer.status().is_success() {
        return Err(refusal(answer, key).await);
    }
    let mut body = answer
        .bytes_stream()
        .map(|piece| piece.map_err(|e| anyhow::Error::from(e.without_url())))
        .boxed();
    let mut read = Vec::new();
    let format = loop {
        if let Some(format) = header(&read)? {
            break format;
        }
        match next(&mut body).await? {
            Some(piece) if read.len() < HEADER => read.extend_from_slice(&piece),
            _ => return Err(bad_sound()),
        }
    };
    read.drain(..format.start);
    let sound = Sound {
        body,
        read,
        left: format.length,
        channels: format.channels,
    };
    let pcm = stream::unfold(Some(sound), |sound| async {
        let mut sound = sound?;
        match sound.piece().await {
            Ok(Some(piece)) => Some((Ok(piece), Some(sound))),
            Ok(None) => None,
            Err(error) => Some((Err(error), None)),
        }
    })
    .boxed();
    Ok(Speech {
        rate: format.rate,
        pcm,
    })
}

/// The sounds of several texts, one after the other. Each is asked once the
/// one before has been read; they must have the same rate. Returns once the
/// header of the first one has arrived.
pub async fn speak_all(http: &reqwest::Client, parts: Vec<(Speaker, String)>) -> Result<Speech> {
    let mut parts = parts.into_iter();
    let (by, text) = parts.next().ok_or_else(bad_sound)?;
    let Speech { rate, pcm } = speak(http, &by, &text).await?;
    let http = http.clone();
    let rest = stream::iter(parts)
        .then(move |(by, text)| {
            let http = http.clone();
            async move {
                match speak(&http, &by, &text).await {
                    Ok(next) if next.rate == rate => next.pcm,
                    Ok(_) => failed(bad_sound()),
                    Err(error) => failed(error),
                }
            }
        })
        .flatten();
    // Nothing follows an error.
    let pcm = stream::unfold(Some(pcm.chain(rest).boxed()), |sound| async {
        let mut sound = sound?;
        let piece = sound.next().await?;
        let more = piece.is_ok().then_some(sound);
        Some((piece, more))
    })
    .boxed();
    Ok(Speech { rate, pcm })
}

fn failed(error: anyhow::Error) -> BoxStream<'static, Result<Bytes>> {
    stream::iter([Err(error)]).boxed()
}

/// `text=…&voice_url=…`, encoded as a form. Written as a query, which has the
/// same form.
fn form(text: &str, voice_url: Option<&str>) -> Result<String> {
    let mut url = reqwest::Url::parse("http://localhost/")?;
    url.query_pairs_mut().append_pair("text", text);
    if let Some(voice) = voice_url {
        url.query_pairs_mut().append_pair("voice_url", voice);
    }
    Ok(url.query().unwrap_or_default().to_owned())
}

fn bad_sound() -> anyhow::Error {
    anyhow!(veloce_i18n::t!("voice.bad_sound"))
}

type Body = BoxStream<'static, Result<Bytes>>;

/// `None` at the end.
async fn next(body: &mut Body) -> Result<Option<Bytes>> {
    tokio::time::timeout(SILENCE, body.next())
        .await
        .map_err(|e| unreachable_error(&e))?
        .transpose()
        .map_err(|e| unreachable_error(&e))
}

/// The sound that follows the header.
struct Sound {
    body: Body,
    /// Received and not yet given.
    read: Vec<u8>,
    /// Bytes of sound to come, `read` included; `None` if the header does not
    /// say.
    left: Option<usize>,
    channels: usize,
}

impl Sound {
    /// The next samples, the channels mixed into one.
    async fn piece(&mut self) -> Result<Option<Bytes>> {
        let frame = 2 * self.channels;
        loop {
            let ready = self.read.len().min(self.left.unwrap_or(usize::MAX));
            let whole = ready - ready % frame;
            if whole > 0 {
                let mono: Vec<u8> = self.read[..whole]
                    .chunks_exact(frame)
                    .flat_map(|samples| {
                        let (samples, _) = samples.as_chunks::<2>();
                        let sum: i32 = samples
                            .iter()
                            .map(|s| i32::from(i16::from_le_bytes(*s)))
                            .sum();
                        // The mean of 16 bit samples has 16 bits.
                        ((sum / self.channels as i32) as i16).to_le_bytes()
                    })
                    .collect();
                self.read.drain(..whole);
                self.left = self.left.map(|left| left - whole);
                return Ok(Some(mono.into()));
            }
            if self.left.is_some_and(|left| left < frame) {
                return Ok(None);
            }
            match next(&mut self.body).await? {
                Some(piece) => self.read.extend_from_slice(&piece),
                None => return Ok(None),
            }
        }
    }
}

struct Format {
    rate: u32,
    channels: usize,
    /// Where the sound starts.
    start: usize,
    length: Option<usize>,
}

/// Reads the header of a WAV of 16 bits PCM. `None`: not all of it is there.
fn header(wav: &[u8]) -> Result<Option<Format>> {
    let u16_at = |at: usize| u16::from_le_bytes([wav[at], wav[at + 1]]);
    let u32_at = |at: usize| u32::from_le_bytes([wav[at], wav[at + 1], wav[at + 2], wav[at + 3]]);
    if wav.len() < 12 {
        return Ok(None);
    }
    if &wav[..4] != b"RIFF" || &wav[8..12] != b"WAVE" {
        return Err(bad_sound());
    }
    let mut at = 12;
    let mut format = None;
    while wav.len() >= at + 8 {
        let size = u32_at(at + 4);
        let data = at + 8;
        match &wav[at..at + 4] {
            b"data" => {
                let (rate, channels) = format.ok_or_else(bad_sound)?;
                // A stream does not know its length yet.
                let length = (size != 0 && size != u32::MAX).then_some(size as usize);
                return Ok(Some(Format {
                    rate,
                    channels,
                    start: data,
                    length,
                }));
            }
            b"fmt " => {
                if size < 16 {
                    return Err(bad_sound());
                }
                if wav.len() < data + 16 {
                    break;
                }
                // 0xFFFE: the extensible form of the same.
                let (kind, channels) = (u16_at(data), u16_at(data + 2));
                let (rate, bits) = (u32_at(data + 4), u16_at(data + 14));
                if !matches!(kind, 1 | 0xFFFE) || bits != 16 || rate == 0 {
                    return Err(bad_sound());
                }
                if !(1..=8).contains(&channels) {
                    return Err(bad_sound());
                }
                format = Some((rate, usize::from(channels)));
            }
            _ => {}
        }
        // A chunk of odd size is padded.
        let size = size as usize;
        at = data.saturating_add(size).saturating_add(size & 1);
        if at > HEADER {
            return Err(bad_sound());
        }
    }
    Ok(None)
}

#[cfg(test)]
#[path = "output_tests.rs"]
mod tests;
