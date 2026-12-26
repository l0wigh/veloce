//! Listening: what was said, as text, by any server that has
//! `POST /audio/transcriptions` as OpenAI does (whisper.cpp, Groq, OpenAI…).

use anyhow::Result;

use super::Remote;

/// Text of `wav` (16 kHz, mono, 16 bits), trimmed; empty if nothing was said.
///
/// `local`: the engine of Veloce, whose `audio_ctx` is set to the length of
/// the audio, which makes a short sentence much faster.
pub async fn transcribe(
    _http: &reqwest::Client,
    _to: &Remote,
    _wav: Vec<u8>,
    _language: Option<&str>,
    _local: bool,
) -> Result<String> {
    todo!("lot B")
}

#[cfg(test)]
#[path = "input_tests.rs"]
mod tests;
