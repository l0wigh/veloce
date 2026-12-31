//! Listening: what was said, as text, by any server that has
//! `POST /audio/transcriptions` as OpenAI does (whisper.cpp, Groq, OpenAI…).

use std::time::Duration;

use anyhow::{Result, anyhow};
use reqwest::header::CONTENT_TYPE;

use super::Remote;

/// Longest transcription.
const LIMIT: Duration = Duration::from_secs(60);
/// Bytes of an error of a server that are read, and characters that are told.
const ERROR_READ: usize = 8192;
const ERROR_TOLD: usize = 300;

/// Text of `wav` (16 kHz, mono, 16 bits), trimmed; empty if nothing was said.
///
/// `local`: the engine of Veloce, whose `audio_ctx` is set to the length of
/// the audio, which makes a short sentence much faster.
pub async fn transcribe(
    http: &reqwest::Client,
    to: &Remote,
    wav: Vec<u8>,
    language: Option<&str>,
    local: bool,
) -> Result<String> {
    let mut random = [0u8; 16];
    getrandom::fill(&mut random).map_err(|e| unreachable_error(&e))?;
    let boundary = format!("veloce-{:032x}", u128::from_le_bytes(random));
    let context = local.then(|| audio_context(wav.len()).to_string());
    let fields = [
        ("model", to.model.as_deref()),
        ("language", language),
        ("response_format", Some("json")),
        ("audio_ctx", context.as_deref()),
    ];
    let mut body = Vec::with_capacity(wav.len() + 1024);
    for (name, value) in fields {
        let Some(value) = value else { continue };
        body.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
            )
            .as_bytes(),
        );
    }
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"speech.wav\"\r\nContent-Type: audio/wav\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(&wav);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());

    let mut request = http
        .post(format!("{}/audio/transcriptions", to.url))
        .header(
            CONTENT_TYPE,
            format!("multipart/form-data; boundary={boundary}"),
        )
        .timeout(LIMIT)
        .body(body);
    if let Some(key) = &to.key {
        request = request.bearer_auth(key);
    }
    text_of(request, to.key.as_deref()).await
}

/// Likewise, by TinyASR (`tinyasr.rs`) at `url`.
pub async fn transcribe_tinyasr(
    http: &reqwest::Client,
    url: &str,
    wav: Vec<u8>,
    language: &str,
) -> Result<String> {
    let request = http
        .post(format!("{url}/transcribe?language={language}"))
        .timeout(LIMIT)
        .body(wav);
    text_of(request, None).await
}

async fn text_of(request: reqwest::RequestBuilder, key: Option<&str>) -> Result<String> {
    let answer = request
        .send()
        .await
        .map_err(|e| unreachable_error(&anyhow::Error::from(e.without_url())))?;
    if !answer.status().is_success() {
        return Err(refusal(answer, key).await);
    }
    let bytes = answer
        .bytes()
        .await
        .map_err(|e| unreachable_error(&anyhow::Error::from(e.without_url())))?;
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap_or_default();
    let text = json["text"]
        .as_str()
        .ok_or_else(|| anyhow!(veloce_i18n::t!("voice.bad_answer")))?;
    // One line, without the spaces around the pieces.
    let text = text.split_ascii_whitespace().collect::<Vec<_>>().join(" ");
    Ok(if made_up(&text) { String::new() } else { text })
}

pub(super) fn unreachable_error(error: &dyn std::fmt::Display) -> anyhow::Error {
    // `{:#}`: with the causes, of an `anyhow::Error`.
    let error = format!("{error:#}");
    anyhow!(veloce_i18n::t!("voice.unreachable", error = error))
}

/// What a server answered instead of the result, without the key, which some
/// servers repeat.
pub(super) async fn refusal(mut answer: reqwest::Response, key: Option<&str>) -> anyhow::Error {
    let status = answer.status();
    let mut read = Vec::new();
    let body = async {
        while read.len() < ERROR_READ
            && let Ok(Some(piece)) = answer.chunk().await
        {
            read.extend_from_slice(&piece);
        }
    };
    // What came in time is told.
    let _ = tokio::time::timeout(Duration::from_secs(5), body).await;
    let mut text = String::from_utf8_lossy(&read).into_owned();
    if let Ok(json) = serde_json::from_str::<serde_json::Value>(&text)
        && let Some(message) = json["error"]["message"]
            .as_str()
            .or_else(|| json["error"].as_str())
    {
        text = message.to_owned();
    }
    if let Some(key) = key.filter(|k| !k.is_empty()) {
        text = text.replace(key, "…");
    }
    let text: String = text.trim().chars().take(ERROR_TOLD).collect();
    anyhow!(veloce_i18n::t!(
        "voice.refused",
        status = status,
        error = text
    ))
}

/// The `audio_ctx` of Whisper for a WAV of `bytes`: 50 units per second of
/// audio and a margin, out of the 1500 of a whole window.
fn audio_context(bytes: usize) -> usize {
    // 640 bytes: 20 ms at 16 kHz, after a header of 44.
    (bytes.saturating_sub(44).div_ceil(640).saturating_add(128)).clamp(512, 1500)
}

/// What Whisper writes when nobody speaks: annotations of noises, punctuation,
/// and the credits of the subtitles it learnt from.
fn made_up(text: &str) -> bool {
    let mut closing = None;
    let spoken = text.chars().any(|c| match closing {
        Some(end) => {
            if c == end {
                closing = None;
            }
            false
        }
        None => {
            closing = match c {
                '[' => Some(']'),
                '(' => Some(')'),
                '*' => Some('*'),
                _ => None,
            };
            c.is_alphanumeric()
        }
    });
    let lower = text.to_lowercase().replace('’', "'");
    let said = lower.trim_end_matches([' ', '.', '!']);
    !spoken
        || (said.starts_with("sous-titres réalisés") && said.ends_with("amara.org"))
        || said.starts_with("sous-titrage société radio-canada")
        || said.starts_with("sous-titrage st'")
        || said == "merci d'avoir regardé cette vidéo"
}

#[cfg(test)]
#[path = "input_tests.rs"]
mod tests;
