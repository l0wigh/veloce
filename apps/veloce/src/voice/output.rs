//! Speaking: a text as sound, played as it is made.

use anyhow::Result;
use futures::stream::BoxStream;
use hyper::body::Bytes;

use super::Remote;

/// Who speaks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Speaker {
    /// Pocket TTS: `POST <url>/tts`, a form with `text`. Its voice was chosen
    /// when it was started.
    Pocket { url: String },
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
pub async fn speak(_http: &reqwest::Client, _by: &Speaker, _text: &str) -> Result<Speech> {
    todo!("lot B")
}

#[cfg(test)]
#[path = "output_tests.rs"]
mod tests;
